use crate::config::workspace::{SourceKind, Workspace, WorkspaceSource};
use anyhow::{Context, Result, bail, ensure};
use pkms_org::{Corpus, parser::ParsedNote};
use serde::Serialize;
use std::path::{Path, PathBuf};

pub(super) struct Document<'a> {
    pub source: &'a WorkspaceSource,
    pub path: PathBuf,
    pub title: String,
    pub text: String,
    pub org: ParsedNote,
}

#[derive(Clone, Serialize)]
pub(super) struct Destination<'a> {
    #[serde(rename = "ref")]
    pub reference: String,
    pub source: &'a str,
    pub path: &'a Path,
    pub title: &'a str,
    pub line: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uuid: Option<&'a str>,
}

impl Document<'_> {
    pub fn id_entries(&self) -> impl Iterator<Item = (&str, usize)> + '_ {
        self.org.uuids.iter().map(|id| (id.as_str(), 1)).chain(
            self.org
                .headings
                .iter()
                .filter_map(|heading| Some((heading.uuid.as_deref()?, heading.line_number))),
        )
    }

    pub fn destination(&self, line: usize, uuid: Option<&str>) -> Destination<'_> {
        let relative = self
            .path
            .strip_prefix(&self.source.root)
            .unwrap_or(&self.path);
        Destination {
            reference: format!(
                "{}:{}",
                self.source.name,
                uuid.map_or_else(|| relative.display().to_string(), str::to_owned)
            ),
            source: &self.source.name,
            path: &self.path,
            title: &self.title,
            line,
            uuid: self
                .org
                .headings
                .iter()
                .find(|heading| heading.line_number == line)
                .and_then(|heading| heading.uuid.as_deref())
                .filter(|id| Some(*id) == uuid)
                .or_else(|| {
                    self.org
                        .uuids
                        .iter()
                        .find(|id| Some(id.as_str()) == uuid)
                        .map(|id| id.as_str())
                })
                .or_else(|| self.org.uuids.first().map(|id| id.as_str())),
        }
    }

    pub fn id_locations(&self, id: &str) -> impl Iterator<Item = usize> + '_ {
        let id = id.to_owned();
        self.id_entries()
            .filter_map(move |(candidate, line)| (candidate == id).then_some(line))
    }
}

pub(super) struct Catalog<'a> {
    pub documents: Vec<Document<'a>>,
    #[cfg(feature = "web")]
    pub projects: std::collections::BTreeMap<&'a str, pkms_web::Project>,
}

#[derive(Serialize)]
pub(super) struct OutlineHeading<'a> {
    pub title: &'a str,
    pub level: usize,
    pub line_number: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uuid: Option<&'a str>,
}

pub(super) fn headings<'a>(
    doc: &'a Document<'_>,
    #[cfg(feature = "web")] catalog: &'a Catalog<'_>,
) -> Vec<OutlineHeading<'a>> {
    #[cfg(feature = "web")]
    if !doc
        .path
        .extension()
        .is_some_and(|ext| ext.eq_ignore_ascii_case("org"))
        && let Some(project) = catalog.projects.get(doc.source.name.as_str())
        && let Some(relative) = doc
            .path
            .strip_prefix(&doc.source.root)
            .ok()
            .and_then(Path::to_str)
    {
        return project
            .headings(relative)
            .map(|heading| OutlineHeading {
                title: heading.title,
                level: heading.level,
                line_number: heading.line,
                uuid: None,
            })
            .collect();
    }
    doc.org
        .headings
        .iter()
        .map(|heading| OutlineHeading {
            title: &heading.title,
            level: heading.level,
            line_number: heading.line_number,
            uuid: heading.uuid.as_deref(),
        })
        .collect()
}

pub(super) fn load(workspace: &Workspace) -> Result<Catalog<'_>> {
    load_where(workspace, |_| true)
}

pub(super) fn load_where(
    workspace: &Workspace,
    select: impl Fn(&WorkspaceSource) -> bool,
) -> Result<Catalog<'_>> {
    #[cfg(feature = "web")]
    let mut projects = std::collections::BTreeMap::new();
    let mut documents = Vec::new();
    for source in workspace.sources.iter().filter(|source| select(source)) {
        if let Some(error) = &source.unavailable {
            bail!("Source '{}' unavailable: {error}", source.name);
        }
        let start = documents.len();
        match source.kind {
            SourceKind::Org => {
                let corpus = Corpus::scan(&source.root, &source.ignore_patterns)
                    .with_context(|| format!("Cannot scan source '{}'", source.name))?;
                for file in corpus.results() {
                    if !source.includes(&file.path) {
                        continue;
                    }
                    let text = file.raw_content.clone().with_context(|| {
                        format!(
                            "Cannot read {}: {}",
                            file.path.display(),
                            file.parse_error.as_deref().unwrap_or_default()
                        )
                    })?;
                    documents.push(Document {
                        source,
                        path: file.path.clone(),
                        title: file.parsed.title.clone().unwrap_or_else(|| {
                            file.path
                                .file_stem()
                                .unwrap_or_default()
                                .to_string_lossy()
                                .into_owned()
                        }),
                        text,
                        org: file.parsed.clone(),
                    });
                }
            }
            SourceKind::Project => {
                #[cfg(feature = "web")]
                projects.insert(source.name.as_str(), read_project(source, &mut documents)?);
                #[cfg(not(feature = "web"))]
                bail!("Project source '{}' requires the web feature", source.name);
            }
        }
        // Keep each source's alias and Org ID namespace available even when
        // search later presents only one occurrence of the same physical file.
        for document in &mut documents[start..] {
            let path = document.path.canonicalize()?;
            ensure!(
                path.starts_with(&source.root),
                "Document is outside source '{}'",
                source.name
            );
            document.path = path;
        }
    }
    Ok(Catalog {
        documents,
        #[cfg(feature = "web")]
        projects,
    })
}

#[cfg(feature = "web")]
fn read_project<'a>(
    source: &'a WorkspaceSource,
    documents: &mut Vec<Document<'a>>,
) -> Result<pkms_web::Project> {
    let project = pkms_web::Project::scan_scoped(&source.root, &source.include_paths)
        .with_context(|| format!("Cannot scan project source '{}'", source.name))?;
    for doc in project.corpus() {
        let path = source.root.join(doc.path);
        if !source.includes(&path) {
            continue;
        }
        let org = if path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("org"))
        {
            pkms_org::parser::parse_note(doc.text)
        } else {
            ParsedNote::empty()
        };
        documents.push(Document {
            source,
            path,
            title: doc.title.to_owned(),
            text: doc.text.to_owned(),
            org,
        });
    }
    Ok(project)
}

pub(super) fn resolve<'a>(
    workspace: &Workspace,
    documents: &'a [Document<'a>],
    target: &str,
) -> Result<(&'a Document<'a>, usize)> {
    let (source, key) = target_parts(workspace, target);
    ensure!(
        workspace.sources.iter().any(|entry| entry.name == source),
        "Source '{source}' is outside workspace '{}'",
        workspace.name
    );
    let in_source = || documents.iter().filter(|doc| doc.source.name == source);
    if let Some(doc) = in_source().find(|doc| {
        doc.path == Path::new(key)
            || doc
                .path
                .strip_prefix(&doc.source.root)
                .is_ok_and(|path| path == Path::new(key))
    }) {
        return Ok((doc, 1));
    }
    let mut matches =
        in_source().flat_map(|doc| doc.id_locations(key).map(move |line| (doc, line)));
    if let Some(found) = matches.next() {
        ensure!(
            matches.next().is_none(),
            "Ambiguous Org ID '{key}' in source '{source}'"
        );
        return Ok(found);
    }
    let mut matches = in_source()
        .filter(|doc| doc.title == key || doc.org.aliases.iter().any(|alias| alias == key));
    let found = matches
        .next()
        .with_context(|| format!("Target '{target}' not found in source '{source}'"))?;
    ensure!(
        matches.next().is_none(),
        "Ambiguous target '{target}' in source '{source}'"
    );
    Ok((found, 1))
}

pub(super) fn target_parts<'a>(workspace: &'a Workspace, target: &'a str) -> (&'a str, &'a str) {
    target.split_once(':').unwrap_or((&workspace.home, target))
}

impl WorkspaceSource {
    pub(super) fn includes(&self, path: &Path) -> bool {
        self.include_paths.is_empty()
            || self.include_paths.iter().any(|prefix| {
                path.strip_prefix(&self.root)
                    .is_ok_and(|relative| relative.starts_with(prefix))
            })
    }
}
