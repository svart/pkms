use crate::config::workspace::{Workspace, WorkspaceSource};
use anyhow::{Context, Result, bail, ensure};
use pkms_db::project::Project;
use pkms_org::parser::ParsedNote;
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
    #[serde(skip)]
    pub included_anchor: Option<String>,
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

    pub fn owning_id_heading(&self, line: usize) -> Option<&pkms_org::parser::Heading> {
        let headings =
            &self.org.headings[..self.org.headings.partition_point(|h| h.line_number <= line)];
        let mut level = usize::MAX;
        headings.iter().rev().find(|heading| {
            if heading.level >= level {
                return false;
            }
            level = heading.level;
            heading.uuid.is_some()
        })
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
            included_anchor: None,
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
}

pub(super) struct Catalog<'a> {
    pub documents: Vec<Document<'a>>,
    pub projects: std::collections::BTreeMap<&'a str, Project>,
}

#[derive(Serialize)]
pub(super) struct OutlineHeading<'a> {
    pub title: &'a str,
    pub level: usize,
    pub line_number: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub uuid: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anchor: Option<&'a str>,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    pub org: Option<OrgHeading<'a>>,
}

#[derive(Serialize)]
pub(super) struct OrgHeading<'a> {
    todo_state: Option<&'a str>,
    tags: &'a [String],
    raw: &'a str,
    priority: Option<char>,
    scheduled: Option<&'a str>,
    deadline: Option<&'a str>,
}

pub(super) fn headings<'a>(
    doc: &'a Document<'_>,
    catalog: &'a Catalog<'_>,
) -> Vec<OutlineHeading<'a>> {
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
                anchor: heading.anchor,
                org: None,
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
            anchor: None,
            org: Some(OrgHeading {
                todo_state: heading.todo_state.as_deref(),
                tags: &heading.tags,
                raw: &heading.raw,
                priority: heading.priority.map(|priority| priority.as_char()),
                scheduled: heading.scheduled.as_deref(),
                deadline: heading.deadline.as_deref(),
            }),
        })
        .collect()
}

pub(super) fn section_destination<'a>(
    doc: &'a Document<'a>,
    heading: &OutlineHeading<'a>,
) -> Destination<'a> {
    let mut dest = doc.destination(heading.line_number, None);
    dest.title = heading.title;
    dest.uuid = heading.uuid;
    dest.reference.push('#');
    if let Some(anchor) = heading.anchor {
        dest.reference
            .push_str(&anchor.replace('%', "%25").replace('#', "%23"));
    } else {
        dest.reference
            .push_str(&format!("h-{}", heading.line_number));
    }
    dest
}

pub(super) fn load(workspace: &Workspace) -> Result<Catalog<'_>> {
    load_where(workspace, |_| true)
}

pub(super) fn load_where(
    workspace: &Workspace,
    select: impl Fn(&WorkspaceSource) -> bool,
) -> Result<Catalog<'_>> {
    let mut projects = std::collections::BTreeMap::new();
    let mut documents = Vec::new();
    for source in workspace.sources.iter().filter(|source| select(source)) {
        if let Some(error) = &source.unavailable {
            bail!("Source '{}' unavailable: {error}", source.name);
        }
        projects.insert(source.name.as_str(), read_project(source, &mut documents)?);
    }
    Ok(Catalog {
        documents,
        projects,
    })
}

fn read_project<'a>(
    source: &'a WorkspaceSource,
    documents: &mut Vec<Document<'a>>,
) -> Result<Project> {
    let project = Project::scan_with_rules(&source.root, &[], &source.ignore_patterns)
        .with_context(|| format!("Cannot scan project source '{}'", source.name))?;
    for doc in project.corpus() {
        let path = source.root.join(doc.path);
        if !source.includes(&path) {
            continue;
        }
        let org = project
            .document(doc.path)
            .and_then(pkms_db::project::Document::org)
            .map_or_else(ParsedNote::empty, |parsed| {
                source.todo_states.as_ref().map_or_else(
                    || parsed.clone(),
                    |states| pkms_org::parser::parse_note_with_todo_states(doc.text, states),
                )
            });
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

pub(super) struct Selection<'a> {
    pub document: &'a Document<'a>,
    pub line: usize,
    pub fragment: Option<String>,
    pub id: Option<&'a str>,
}

impl<'a> Selection<'a> {
    pub fn destination(&self, line: usize) -> Destination<'a> {
        let mut destination = self.document.destination(line, self.id);
        if let Some(fragment) = &self.fragment {
            destination.reference.push('#');
            destination.reference.push_str(fragment);
        }
        destination
    }
}

pub(super) fn resolve<'a>(
    workspace: &Workspace,
    catalog: &'a Catalog<'a>,
    target: &str,
) -> Result<Selection<'a>> {
    let (source, key) = target_parts(workspace, target);
    ensure!(
        workspace.sources.iter().any(|entry| entry.name == source),
        "Source '{source}' is outside workspace '{}'",
        workspace.name
    );
    let in_source = || {
        catalog
            .documents
            .iter()
            .filter(|doc| doc.source.name == source)
    };
    let at_path = |key: &str| {
        in_source().find(|doc| {
            doc.path == Path::new(key)
                || doc
                    .path
                    .strip_prefix(&doc.source.root)
                    .is_ok_and(|path| path == Path::new(key))
        })
    };
    if let Some(document) = at_path(key) {
        return Ok(Selection {
            document,
            line: 1,
            fragment: None,
            id: None,
        });
    }
    if let Some((path, fragment)) = key.rsplit_once('#')
        && let Some(document) = at_path(path)
    {
        let relative = document.path.strip_prefix(&document.source.root)?;
        let line = catalog
            .projects
            .get(source)
            .and_then(|project| project.section_line(relative.to_str()?, fragment, false))
            .with_context(|| format!("Section '{fragment}' not found in '{path}'"))?;
        return Ok(Selection {
            document,
            line,
            fragment: Some(fragment.to_owned()),
            id: None,
        });
    }
    let mut matches = in_source().flat_map(|doc| {
        doc.id_entries()
            .filter_map(move |(id, line)| (id == key).then_some((doc, id, line)))
    });
    if let Some((document, id, line)) = matches.next() {
        ensure!(
            matches.next().is_none(),
            "Ambiguous Org ID '{key}' in source '{source}'"
        );
        return Ok(Selection {
            document,
            line,
            fragment: None,
            id: Some(id),
        });
    }
    let mut matches = in_source()
        .filter(|doc| doc.title == key || doc.org.aliases.iter().any(|alias| alias == key));
    let document = matches
        .next()
        .with_context(|| format!("Target '{target}' not found in source '{source}'"))?;
    ensure!(
        matches.next().is_none(),
        "Ambiguous target '{target}' in source '{source}'"
    );
    Ok(Selection {
        document,
        line: 1,
        fragment: None,
        id: None,
    })
}

pub(super) fn target_parts<'a>(workspace: &'a Workspace, target: &'a str) -> (&'a str, &'a str) {
    target.split_once(':').unwrap_or((&workspace.home, target))
}

impl WorkspaceSource {
    pub(super) fn includes(&self, path: &Path) -> bool {
        path.starts_with(&self.root)
    }
}
