use anyhow::{Context, Result, ensure};
use ignore::WalkBuilder;
use pkms_md as markdown;
use pkms_org::discovery::IgnorePatterns;
use pkms_org::parser::{LINK_RE, ParsedNote, parse_note, strip_org_links};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::fs;
use std::path::{Component, Path, PathBuf};

mod cli;
pub mod graph;
mod linked;
pub use cli::{ProjectDocument, ProjectHeading, ProjectLink};
pub use linked::{LinkedDocument, LinkedTarget};

const INDEX: &str = ".pkms-graph.json";

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Format {
    Org,
    Markdown,
    Text,
}

impl Format {
    fn from_path(path: &Path) -> Option<Self> {
        match extension(path).as_str() {
            "org" => Some(Self::Org),
            "md" | "markdown" => Some(Self::Markdown),
            "tex" | "bib" | "txt" | "html" => Some(Self::Text),
            _ => None,
        }
    }
}

#[derive(Clone)]
pub struct Section {
    pub title: String,
    pub level: usize,
    pub line: usize,
    anchor: Option<String>,
}

pub struct SectionLocation {
    pub line: usize,
    pub included_anchor: Option<String>,
}

#[derive(Clone)]
pub struct Document {
    pub id: String,
    pub path: PathBuf,
    pub title: String,
    pub format: Format,
    pub bibliography_only: bool,
    pub index_only: bool,
    pub unindexed_title: Option<String>,
    pub content: String,
    pub sections: Vec<Section>,
    pub source_anchors: BTreeSet<usize>,
    org: Option<ParsedNote>,
    declarations: BTreeMap<String, usize>,
    includes: BTreeMap<usize, String>,
    links: HashMap<String, Link>,
    linked_root: Option<PathBuf>,
    pub linked_source: Option<String>,
}

#[derive(Clone)]
pub enum Link {
    Document {
        id: String,
        line: Option<usize>,
    },
    Asset {
        path: PathBuf,
        fragment: Option<String>,
    },
}

pub struct Project {
    pub documents: BTreeMap<String, Document>,
    pub relations: Vec<Relation>,
    pub diagnostics: Vec<Diagnostic>,
    root: PathBuf,
    linked_aliases: HashMap<String, String>,
    file_aliases: HashMap<PathBuf, Vec<PathBuf>>,
    available: BTreeSet<PathBuf>,
}

#[derive(Clone, Copy, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "lowercase")]
pub enum RelationKind {
    Link,
    Citation,
    Bibliography,
}

impl RelationKind {
    pub fn label(self) -> &'static str {
        match self {
            Self::Link => "Link",
            Self::Citation => "Citation",
            Self::Bibliography => "Bibliography",
        }
    }
}

#[derive(Deserialize)]
struct Overlay {
    version: u64,
    #[serde(default)]
    documents: Vec<OverlayDocument>,
    #[serde(default)]
    edges: Vec<Relation>,
}

#[derive(Deserialize)]
struct OverlayDocument {
    path: String,
    title: Option<String>,
    #[serde(default)]
    bibliography_only: bool,
}

#[derive(Deserialize)]
pub struct Relation {
    pub source: String,
    pub target: String,
    pub kind: RelationKind,
    pub evidence: Option<Evidence>,
}

#[derive(Deserialize)]
pub struct Evidence {
    pub path: String,
    pub line: usize,
    pub text: String,
}

#[derive(Clone, Serialize)]
pub struct Diagnostic {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub line: Option<usize>,
    pub source: String,
    pub target: String,
    pub reason: &'static str,
}

pub fn inventory_with_rules(
    root: &Path,
    prefixes: &[PathBuf],
    ignore_patterns: &[String],
) -> Result<NoteInventory> {
    let mut files = Vec::new();
    let ignore_patterns = IgnorePatterns::new(ignore_patterns);
    let selected_root = root.to_path_buf();
    let prefixes = prefixes.to_vec();
    for entry in WalkBuilder::new(root)
        .parents(false)
        .require_git(false)
        .git_global(false)
        .follow_links(false)
        .filter_entry(move |entry| {
            if entry.depth() == 0 {
                return true;
            }
            let directory = entry.file_type().is_some_and(|kind| kind.is_dir());
            let name = entry.file_name().to_string_lossy();
            let relative = entry
                .path()
                .strip_prefix(&selected_root)
                .unwrap_or(entry.path());
            if (directory && is_build_directory(&name)) || ignore_patterns.matches(&name, relative)
            {
                return false;
            }
            prefixes.is_empty()
                || prefixes.iter().any(|prefix| {
                    relative.starts_with(prefix) || (directory && prefix.starts_with(relative))
                })
        })
        .build()
    {
        let entry = entry?;
        if entry
            .file_type()
            .is_some_and(|kind| kind.is_file() || kind.is_symlink())
        {
            let path = entry.into_path();
            let metadata = fs::symlink_metadata(&path)?;
            files.push((path, metadata.modified()?, metadata.len()));
        }
    }
    let overlay = root.join(INDEX);
    if let Ok(metadata) = fs::symlink_metadata(&overlay) {
        files.push((overlay, metadata.modified()?, metadata.len()));
    }
    files.sort_unstable_by(|a, b| a.0.cmp(&b.0));
    Ok(files)
}

fn is_build_directory(name: &str) -> bool {
    matches!(
        name,
        "build" | "_build" | "target" | "dist" | "node_modules" | "out" | "__pycache__"
    )
}

fn extension(path: &Path) -> String {
    path.extension()
        .and_then(|ext| ext.to_str())
        .unwrap_or_default()
        .to_ascii_lowercase()
}

fn stable_id(root: &Path, path: &Path) -> Option<String> {
    let relative = path.strip_prefix(root).ok()?;
    relative
        .components()
        .map(|part| match part {
            Component::Normal(value) => value.to_str(),
            _ => None,
        })
        .collect::<Option<Vec<_>>>()
        .map(|parts| parts.join("/"))
}

fn safe_file(root: &Path, path: &Path) -> Option<PathBuf> {
    let resolved = path.canonicalize().ok()?;
    (resolved.starts_with(root) && resolved.is_file()).then_some(resolved)
}

impl Project {
    pub fn load(root: &Path, inventory: &NoteInventory) -> Result<Self> {
        let available: BTreeSet<_> = inventory
            .iter()
            .map(|(path, _, _)| path.as_path())
            .collect();
        let mut project = Self {
            documents: BTreeMap::new(),
            relations: Vec::new(),
            diagnostics: Vec::new(),
            root: root.to_owned(),
            linked_aliases: HashMap::new(),
            file_aliases: HashMap::new(),
            available: available.iter().map(|path| path.to_path_buf()).collect(),
        };
        let index = root.join(INDEX);
        let overlay = if available.contains(index.as_path()) {
            let path = safe_file(root, &index)
                .filter(|path| path == &index)
                .context("Project graph index must be a regular file inside the project")?;
            let overlay: Overlay =
                serde_json::from_slice(&fs::read(path)?).context("Invalid .pkms-graph.json")?;
            ensure!(
                overlay.version == 1,
                "Unsupported .pkms-graph.json version {}",
                overlay.version
            );
            Some(overlay)
        } else {
            None
        };
        for path in &available {
            let Some(format @ (Format::Org | Format::Markdown)) = Format::from_path(path) else {
                continue;
            };
            let Some(id) = stable_id(root, path) else {
                continue;
            };
            let Ok(canonical) = path.canonicalize() else {
                project.diagnose(&id, &id, "document is unavailable inside the project");
                continue;
            };
            if !canonical.starts_with(root)
                || !available.contains(canonical.as_path())
                || !canonical.is_file()
            {
                continue;
            }
            if canonical.as_path() != *path {
                project
                    .file_aliases
                    .entry(canonical)
                    .or_default()
                    .push(path.to_path_buf());
                continue;
            }
            project.add_document(id, canonical, format, None);
        }
        if let Some(overlay) = &overlay {
            for entry in &overlay.documents {
                let path = root.join(&entry.path);
                let candidate =
                    safe_file(root, &path).filter(|path| available.contains(path.as_path()));
                if let Some((id, path)) =
                    candidate.and_then(|path| Some((stable_id(root, &path)?, path)))
                    && let Some(format) = Format::from_path(&path)
                    && relative_path(&entry.path).is_some()
                {
                    if let Some(doc) = project.documents.get_mut(&id) {
                        doc.bibliography_only = entry.bibliography_only;
                        if let Some(title) = &entry.title {
                            doc.unindexed_title.get_or_insert_with(|| doc.title.clone());
                            doc.title.clone_from(title);
                        }
                    } else {
                        project.add_document(id.clone(), path, format, entry.title.as_deref());
                        if let Some(doc) = project.documents.get_mut(&id) {
                            doc.bibliography_only = entry.bibliography_only;
                            doc.index_only = true;
                        }
                    }
                } else {
                    project.diagnose(INDEX, &entry.path, "index document unavailable");
                }
            }
        }
        project.resolve_links(&available);
        if let Some(overlay) = overlay {
            project.add_relations(overlay.edges);
        }
        project.collect_source_anchors();
        Ok(project)
    }

    fn add_document(&mut self, id: String, path: PathBuf, format: Format, title: Option<&str>) {
        match fs::read_to_string(&path) {
            Ok(content) => {
                let mut document = Document::new(id.clone(), path, format, content);
                if let Some(title) = title {
                    title.clone_into(&mut document.title);
                }
                self.documents.insert(id, document);
            }
            Err(_) => self.diagnose(&id, &id, "document is not readable UTF-8"),
        }
    }

    pub fn document(&self, id: &str) -> Option<&Document> {
        let id = self.linked_aliases.get(id).map_or(id, String::as_str);
        if let Some(document) = self.documents.get(id) {
            return Some(document);
        }
        if let Some((source, path)) = id.split_once(':') {
            let root = self.documents.values().find_map(|doc| {
                (doc.linked_source.as_deref() == Some(source))
                    .then_some(doc.linked_root.as_deref())
                    .flatten()
            })?;
            let canonical = safe_file(root, &root.join(relative_path(path)?))?;
            let reference = format!("{source}:{}", stable_id(root, &canonical)?);
            return self
                .documents
                .get(self.linked_aliases.get(&reference).unwrap_or(&reference));
        }
        let path = relative_path(id)?;
        let key = stable_id(&self.root, &self.root.join(path))?;
        self.documents.get(&key).or_else(|| {
            let canonical = safe_file(&self.root, &self.root.join(path))?;
            self.documents.get(&stable_id(&self.root, &canonical)?)
        })
    }

    pub fn contains_local_file(&self, canonical: &Path) -> bool {
        canonical.starts_with(&self.root)
            && self.available.contains(canonical)
            && canonical != self.root.join(INDEX)
            && canonical.is_file()
    }

    pub fn file_link_candidate<'a>(
        &self,
        source: &Path,
        org: bool,
        target: &'a str,
    ) -> std::result::Result<Option<LocalLinkCandidate<'a>>, &'static str> {
        let Some(candidate) = local_link_path(source, org, target) else {
            return Ok(None);
        };
        match resolve_local_link(candidate) {
            Err(LinkPathError::Missing) => {}
            result => return result.map(Some).map_err(LinkPathError::message),
        }

        // A document can be installed by symlink at the location its links expect.
        let mut found = None;
        for alias in self.file_aliases.get(source).into_iter().flatten() {
            let Some(candidate) = local_link_path(alias, org, target) else {
                continue;
            };
            if let Ok(candidate) = resolve_local_link(candidate) {
                if found
                    .as_ref()
                    .is_some_and(|previous: &LocalLinkCandidate<'_>| {
                        previous.path != candidate.path
                    })
                {
                    return Err("relative target differs across document symlinks");
                }
                found = Some(candidate);
            }
        }
        found
            .map(Some)
            .ok_or_else(|| LinkPathError::Missing.message())
    }

    pub fn safe_asset_path(&self, document: &Document, path: &Path) -> Option<PathBuf> {
        let root = document.linked_root.as_deref().unwrap_or(&self.root);
        safe_file(root, path).filter(|resolved| resolved == path)
    }

    pub fn editor_path(&self, document: &Document) -> Option<PathBuf> {
        let root = document.linked_root.as_deref().unwrap_or(&self.root);
        safe_file(root, &document.path).filter(|path| path == &document.path)
    }

    fn diagnose(&mut self, source: &str, target: &str, reason: &'static str) {
        self.diagnostics.push(Diagnostic {
            line: None,
            source: source.into(),
            target: target.into(),
            reason,
        });
    }

    fn resolve_links(&mut self, available: &BTreeSet<&Path>) {
        let mut ids = HashMap::new();
        for document in self.documents.values() {
            for (id, line) in document.org_ids() {
                ids.entry(id)
                    .and_modify(|location| *location = None)
                    .or_insert(Some((document.id.as_str(), line)));
            }
        }
        let mut found = Vec::new();
        for document in self.documents.values() {
            for (target, line) in &document.declarations {
                found.push((
                    document.id.clone(),
                    target.clone(),
                    *line,
                    self.resolve_link(document, target, available, &ids),
                ));
            }
        }
        for (source, target, line, result) in found {
            match result {
                Ok(Some(link)) => {
                    if let Link::Document { id, .. } = &link
                        && *id != source
                    {
                        self.relations.push(Relation {
                            source: source.clone(),
                            target: id.clone(),
                            kind: RelationKind::Link,
                            evidence: None,
                        });
                    }
                    if let Some(doc) = self.documents.get_mut(&source) {
                        doc.links.insert(target, link);
                    }
                }
                Ok(None) => {}
                Err(reason) => self.diagnostics.push(Diagnostic {
                    source,
                    target,
                    line: Some(line),
                    reason,
                }),
            }
        }
    }

    fn resolve_link(
        &self,
        source: &Document,
        target: &str,
        available: &BTreeSet<&Path>,
        ids: &HashMap<&str, Option<(&str, Option<usize>)>>,
    ) -> std::result::Result<Option<Link>, &'static str> {
        if let Some(id) = target.strip_prefix("id:") {
            let (id, line) = ids
                .get(id)
                .copied()
                .flatten()
                .ok_or("Org ID missing or ambiguous")?;
            return Ok(Some(Link::Document {
                id: id.into(),
                line,
            }));
        }
        let Some(LocalLinkCandidate {
            path: canonical,
            fragment,
            org_search,
        }) = self.file_link_candidate(&source.path, source.format == Format::Org, target)?
        else {
            return Ok(None);
        };
        if !canonical.starts_with(&self.root) {
            return Err("target outside project");
        }
        if !canonical.is_file() {
            return Err("target is not a file");
        }
        if !available.contains(canonical.as_path()) || canonical == self.root.join(INDEX) {
            return Err("target is hidden or ignored");
        }
        let id = stable_id(&self.root, &canonical).ok_or("unsupported project path")?;
        if let Some(document) = self.documents.get(&id) {
            let line = fragment
                .filter(|value| !value.is_empty())
                .map(|value| {
                    self.resolve_document_section(
                        document,
                        &percent_decode_url_path(value),
                        org_search,
                    )
                    .map(|location| location.line)
                    .ok_or("section missing")
                })
                .transpose()?;
            return Ok(Some(Link::Document { id, line }));
        }
        let fragment = if extension(&canonical) == "pdf" {
            fragment.and_then(|s| {
                let value = s.strip_prefix("page=").unwrap_or(s);
                pkms_org::link_check::pdf_page_number(value).map(|page| format!("page={page}"))
            })
        } else {
            None
        };
        Ok(Some(Link::Asset {
            path: canonical,
            fragment,
        }))
    }

    fn add_relations(&mut self, relations: Vec<Relation>) {
        for mut relation in relations {
            let source = self.document(&relation.source).map(|doc| &doc.id);
            let target = self.document(&relation.target).map(|doc| &doc.id);
            if let (Some(source), Some(target)) = (source, target)
                && relation.kind != RelationKind::Link
            {
                relation.source.clone_from(source);
                relation.target.clone_from(target);
                if relation.evidence.as_ref().is_some_and(|evidence| {
                    evidence.line == 0
                        || self
                            .document(&evidence.path)
                            .is_none_or(|doc| doc.content.lines().nth(evidence.line - 1).is_none())
                }) {
                    self.diagnose(
                        INDEX,
                        &relation.source,
                        "invalid relation evidence location",
                    );
                    relation.evidence = None;
                }
                self.relations.push(relation);
            } else {
                let invalid = format!("{} → {}", relation.source, relation.target);
                self.diagnose(INDEX, &invalid, "index edge unavailable");
            }
        }
    }

    fn resolve_document_section(
        &self,
        document: &Document,
        section: &str,
        org_search: bool,
    ) -> Option<SectionLocation> {
        if let Some(line) = document.resolve_section(section, org_search) {
            return Some(SectionLocation {
                line,
                included_anchor: None,
            });
        }
        let section = section.trim_start_matches('#');
        let parent = document.path.parent()?;
        document.includes.iter().find_map(|(&line, path)| {
            let path = Path::new(path);
            if path.is_absolute() {
                return None;
            }
            let included_path = safe_file(&self.root, &parent.join(path))?;
            let included = self
                .documents
                .get(&stable_id(&self.root, &included_path)?)?;
            included
                .sections
                .iter()
                .any(|heading| heading.anchor.as_deref() == Some(section))
                .then(|| SectionLocation {
                    line,
                    included_anchor: Some(section.to_owned()),
                })
        })
    }

    fn collect_source_anchors(&mut self) {
        let mut anchors = Vec::new();
        for doc in self.documents.values() {
            for link in doc.links.values() {
                if let Link::Document {
                    id,
                    line: Some(line),
                } = link
                {
                    anchors.push((id.clone(), *line));
                }
            }
        }
        for relation in &self.relations {
            if let Some(evidence) = &relation.evidence
                && let Some(doc) = self.document(&evidence.path)
                && let Some(line) = doc.location_line(evidence.line)
            {
                anchors.push((doc.id.clone(), line));
            }
        }
        for (id, line) in anchors {
            let document = self
                .documents
                .get_mut(&id)
                .expect("resolved project document");
            if document.format == Format::Org
                && !document.sections.iter().any(|section| section.line == line)
            {
                document.source_anchors.insert(line);
            }
        }
    }
}

impl Document {
    fn new(id: String, path: PathBuf, format: Format, content: String) -> Self {
        let mut title = None;
        let mut sections = Vec::new();
        let mut declarations = BTreeMap::new();
        let mut includes = BTreeMap::new();
        let mut org = None;
        match format {
            Format::Org => {
                let parsed = parse_note(&content);
                title.clone_from(&parsed.title);
                let lines: Vec<_> = content.lines().collect();
                for heading in &parsed.headings {
                    let following = &lines[heading.line_number..];
                    let anchor = following
                        .iter()
                        .take_while(|line| !line.trim().is_empty() && !line.starts_with('*'))
                        .find_map(|line| property(line, "CUSTOM_ID"));
                    sections.push(Section {
                        title: strip_org_links(&heading.title),
                        level: heading.level,
                        line: heading.line_number,
                        anchor,
                    });
                }
                org = Some(parsed);
                let mut literal_block = false;
                for (index, line) in lines.into_iter().enumerate() {
                    let trimmed = line.trim();
                    let lower = trimmed.to_ascii_lowercase();
                    if lower.starts_with("#+begin_")
                        && !matches!(
                            lower[8..].split_whitespace().next(),
                            Some("quote" | "verse" | "center")
                        )
                    {
                        literal_block = true;
                    } else if lower.starts_with("#+end_") {
                        literal_block = false;
                    } else if !literal_block && !trimmed.starts_with("# ") {
                        for link in LINK_RE.captures_iter(line) {
                            declarations.entry(link[1].to_owned()).or_insert(index + 1);
                        }
                    }
                }
            }
            Format::Markdown => {
                let metadata = markdown::project_metadata(&content);
                title = metadata
                    .headings
                    .iter()
                    .find(|heading| heading.level == 1)
                    .map(|heading| heading.title.clone());
                declarations = metadata.declarations;
                includes = metadata.includes;
                let anchors = markdown::anchors(&metadata.headings);
                sections.extend(metadata.headings.into_iter().zip(anchors).map(
                    |(heading, anchor)| Section {
                        title: heading.title,
                        level: heading.level,
                        line: heading.line_number,
                        anchor: Some(anchor),
                    },
                ));
            }
            Format::Text => {}
        }
        let title = title.unwrap_or_else(|| {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned()
        });
        Self {
            id,
            path,
            title,
            format,
            bibliography_only: false,
            index_only: false,
            unindexed_title: None,
            content,
            sections,
            source_anchors: BTreeSet::new(),
            org,
            declarations,
            includes,
            links: HashMap::new(),
            linked_root: None,
            linked_source: None,
        }
    }

    pub(crate) fn resolve_section(&self, section: &str, org_search: bool) -> Option<usize> {
        if org_search
            && let Some(pattern) = section
                .strip_prefix('/')
                .and_then(|value| value.strip_suffix('/'))
        {
            return pkms_org::parser::find_regexp_line(&self.content, pattern);
        }
        let plain_search = org_search && !section.starts_with(['#', '*']);
        if plain_search && let Ok(line) = section.parse::<usize>() {
            return self.location_line(line);
        }
        let heading_search = org_search && section.starts_with('*');
        let section = section.trim_start_matches(['#', '*']);
        let mut anchors = self
            .sections
            .iter()
            .filter(|heading| heading.anchor.as_deref() == Some(section));
        if let Some(found) = anchors.next() {
            return anchors.next().is_none().then_some(found.line);
        }
        if let Some(found) = self
            .sections
            .iter()
            .find(|heading| heading.title.eq_ignore_ascii_case(section))
        {
            return Some(found.line);
        }
        if heading_search
            && let Some((first_word, title)) = section.split_once(char::is_whitespace)
            && let Some(org) = &self.org
            && let Some(heading) = org.headings.iter().find(|heading| {
                heading.todo_state.as_ref().is_some_and(|state| {
                    state.as_str().eq_ignore_ascii_case(first_word)
                        && strip_org_links(&heading.title).eq_ignore_ascii_case(title.trim_start())
                })
            })
        {
            return Some(heading.line_number);
        }
        if self.format == Format::Org {
            let mut used = BTreeSet::new();
            for heading in &self.sections {
                let base = slug(&heading.title);
                let mut anchor = base.clone();
                let mut duplicate = 0;
                while !used.insert(anchor.clone()) {
                    duplicate += 1;
                    anchor = format!("{base}-{duplicate}");
                }
                if anchor == section {
                    return Some(heading.line);
                }
            }
        }
        if let Some(line) = section
            .strip_prefix("h-")
            .and_then(|line| line.parse().ok())
        {
            return self.location_line(line);
        }
        if plain_search {
            return self
                .content
                .lines()
                .position(|line| line.contains(section))
                .map(|index| index + 1);
        }
        None
    }

    pub fn location_line(&self, line: usize) -> Option<usize> {
        if line == 0 || self.content.lines().nth(line - 1).is_none() {
            return None;
        }
        if self.format != Format::Markdown {
            return Some(line);
        }
        self.sections
            .iter()
            .rev()
            .find(|heading| heading.line <= line)
            .map(|heading| heading.line)
    }
}

pub type NoteInventory = Vec<(PathBuf, std::time::SystemTime, u64)>;

pub struct LocalLinkCandidate<'a> {
    pub path: PathBuf,
    pub fragment: Option<&'a str>,
    pub org_search: bool,
}

/// Parse and locate a declared local file target without applying project scope.
/// The caller checks the candidate against its own visible inventory.
pub fn local_link_candidate<'a>(
    source: &Path,
    org: bool,
    target: &'a str,
) -> std::result::Result<Option<LocalLinkCandidate<'a>>, &'static str> {
    local_link_path(source, org, target)
        .map(resolve_local_link)
        .transpose()
        .map_err(LinkPathError::message)
}

enum LinkPathError {
    Missing,
    Inaccessible,
    BrokenSymlink,
}

impl LinkPathError {
    fn message(self) -> &'static str {
        match self {
            Self::Missing | Self::Inaccessible => "target missing or inaccessible",
            Self::BrokenSymlink => "symlink target missing or inaccessible",
        }
    }
}

fn resolve_local_link(
    mut candidate: LocalLinkCandidate<'_>,
) -> std::result::Result<LocalLinkCandidate<'_>, LinkPathError> {
    candidate.path = candidate.path.canonicalize().map_err(|error| {
        if candidate.path.is_symlink() {
            LinkPathError::BrokenSymlink
        } else if error.kind() == std::io::ErrorKind::NotFound {
            LinkPathError::Missing
        } else {
            LinkPathError::Inaccessible
        }
    })?;
    if candidate.path.is_dir()
        && let Some(entry) = [
            "README.md",
            "README.org",
            "README.markdown",
            "index.md",
            "index.org",
        ]
        .iter()
        .map(|name| candidate.path.join(name))
        .find_map(|path| path.canonicalize().ok().filter(|path| path.is_file()))
    // A directory remains a valid destination without a landing document.
    {
        candidate.path = entry;
    }
    Ok(candidate)
}

/// Validate a section in a document that was not loaded into the project.
pub fn local_document_section_exists(path: &Path, section: &str, org_search: bool) -> Option<bool> {
    let Some(format @ (Format::Org | Format::Markdown)) = Format::from_path(path) else {
        return None;
    };
    Some(fs::read_to_string(path).is_ok_and(|content| {
        Document::new(String::new(), path.to_owned(), format, content)
            .resolve_section(section, org_search)
            .is_some()
    }))
}

pub(crate) fn local_link_path<'a>(
    source: &Path,
    org: bool,
    target: &'a str,
) -> Option<LocalLinkCandidate<'a>> {
    let target = target
        .strip_prefix("file:")
        .or_else(|| target.strip_prefix("pdf:"))
        .unwrap_or(target);
    if target.starts_with("//") || target.contains("://") || target.starts_with("mailto:") {
        return None;
    }
    let org_search = org && target.contains("::");
    let (raw_path, fragment) = if org_search && let Some((path, section)) = target.split_once("::")
    {
        (path, Some(section))
    } else {
        target
            .split_once('#')
            .map_or((target, None), |(path, section)| (path, Some(section)))
    };
    let decoded = percent_decode_url_path(raw_path);
    if decoded.contains(':') || decoded.starts_with("~/") || decoded.starts_with('?') {
        return None;
    }
    let path = if decoded.is_empty() {
        source.to_path_buf()
    } else {
        source
            .parent()
            .unwrap_or_else(|| Path::new(""))
            .join(decoded)
    };
    Some(LocalLinkCandidate {
        path,
        fragment,
        org_search,
    })
}

fn slug(title: &str) -> String {
    title
        .to_lowercase()
        .chars()
        .filter_map(|ch| {
            if ch.is_alphanumeric() || matches!(ch, '-' | '_') {
                Some(ch)
            } else if ch.is_whitespace() {
                Some('-')
            } else {
                None
            }
        })
        .collect()
}

fn property(line: &str, name: &str) -> Option<String> {
    let (key, value) = line.trim().strip_prefix(':')?.split_once(':')?;
    key.eq_ignore_ascii_case(name)
        .then(|| value.trim().to_owned())
}

fn relative_path(id: &str) -> Option<&Path> {
    let path = Path::new(id);
    (!id.is_empty()
        && !path.is_absolute()
        && path
            .components()
            .all(|part| matches!(part, Component::Normal(_) | Component::CurDir)))
    .then_some(path)
}

impl Document {
    pub fn org(&self) -> Option<&ParsedNote> {
        self.org.as_ref()
    }

    pub fn org_ids(&self) -> impl Iterator<Item = (&str, Option<usize>)> + '_ {
        self.org.iter().flat_map(|parsed| {
            parsed.uuids.iter().map(|id| (id.as_str(), None)).chain(
                parsed.headings.iter().filter_map(|heading| {
                    Some((heading.uuid.as_deref()?, Some(heading.line_number)))
                }),
            )
        })
    }

    pub fn resolved_link(&self, target: &str) -> Option<&Link> {
        self.links.get(target)
    }
}

pub fn percent_decode_url_path(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut decoded = Vec::with_capacity(bytes.len());
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] == b'%'
            && index + 2 < bytes.len()
            && let Ok(hex) = std::str::from_utf8(&bytes[index + 1..index + 3])
            && let Ok(byte) = u8::from_str_radix(hex, 16)
        {
            decoded.push(byte);
            index += 3;
        } else {
            decoded.push(bytes[index]);
            index += 1;
        }
    }
    String::from_utf8_lossy(&decoded).into_owned()
}
