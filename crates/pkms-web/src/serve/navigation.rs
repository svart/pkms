use super::inline::{percent_encode, strip_org_emphasis};
use super::project::{self, Format, Project, RelationKind};
use pkms_org::NoteId;
use pkms_org::graph::Graph;
use pkms_org::parser::{Link, inherited_heading_tags, strip_org_links};
use serde::Serialize;
use std::borrow::Cow;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

#[derive(Serialize)]
pub(super) struct Destination {
    pub title: Arc<str>,
    pub href: Arc<str>,
    pub kind: &'static str,
    pub context: Arc<str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<Arc<str>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub level: Option<usize>,
}

struct SearchLocation {
    title: Arc<str>,
    href: Arc<str>,
    context: Arc<str>,
    tags: Arc<[String]>,
    note: Arc<str>,
    source: Option<Arc<str>>,
    level: Option<usize>,
}

struct Entry {
    destination: Destination,
    text: String,
    original: Option<String>,
    note_ids: Box<[NoteId]>,
    tags: Arc<[String]>,
    note: Arc<str>,
}

#[derive(Serialize)]
pub(super) struct SearchMatch<'a> {
    #[serde(flatten)]
    destination: &'a Destination,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    excerpt: Vec<ExcerptPart>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    highlights: Vec<Highlight>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    case_sensitive: bool,
}

#[derive(Serialize)]
struct ExcerptPart {
    text: String,
    matched: bool,
}

#[derive(Serialize)]
struct Highlight {
    value: String,
    whole_word: bool,
}

#[derive(Serialize)]
struct GraphNode {
    id: String,
    href: String,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    daily: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    bibliography_only: bool,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    index_only: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    unindexed_title: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
struct Edge {
    source: usize,
    target: usize,
    containment: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<RelationKind>,
}

#[derive(Serialize)]
pub(super) struct GraphView<'a> {
    generation: u64,
    nodes: &'a [GraphNode],
    edges: &'a BTreeSet<Edge>,
}

#[derive(Default)]
pub(crate) struct Navigation {
    pub(super) generation: u64,
    files: HashMap<String, usize>,
    by_path: HashMap<std::path::PathBuf, usize>,
    entries: Vec<Entry>,
    tags: BTreeMap<String, Destination>,
    nodes: Vec<GraphNode>,
    indices: HashMap<String, usize>,
    edges: BTreeSet<Edge>,
}

pub(super) fn note_href(id: &str) -> String {
    format!("/?id={}", percent_encode(id))
}

fn section_href(base: &str, line: usize, generation: u64) -> String {
    format!("{base}&line={line}&generation={generation}#h-{line}")
}

impl Navigation {
    pub(crate) fn new(graph: &Graph, root: &Path, generation: u64) -> Self {
        let mut navigation = Self {
            generation,
            ..Self::default()
        };
        let mut nodes: Vec<_> = graph.nodes().collect();
        nodes.sort_unstable_by(|a, b| a.uuid.cmp(&b.uuid));
        for node in nodes {
            let id = node.uuid.to_string();
            navigation
                .indices
                .insert(id.clone(), navigation.nodes.len());
            navigation.nodes.push(GraphNode {
                href: note_href(&id),
                parent: graph.primary_uuid_for_heading(&id).map(str::to_owned),
                daily: node
                    .path
                    .strip_prefix(root)
                    .unwrap_or(&node.path)
                    .parent()
                    .is_some_and(|path| {
                        path.components().any(|component| {
                            matches!(component.as_os_str().to_str(), Some("daily" | "dailies"))
                        })
                    }),
                id,
                title: node.title.clone(),
                source: None,
                bibliography_only: false,
                index_only: false,
                unindexed_title: None,
            });
        }
        for (index, file) in graph.files().iter().enumerate() {
            let Some(raw) = &file.raw_content else {
                continue;
            };
            navigation.by_path.insert(file.path.clone(), index);
            let parsed = &file.parsed;
            let title = parsed.title.clone().unwrap_or_else(|| {
                file.path
                    .file_stem()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .into_owned()
            });
            let primary = parsed
                .uuids
                .first()
                .filter(|id| graph.node(id).is_some_and(|node| node.path == file.path));
            let href = if let Some(id) = primary {
                note_href(id)
            } else {
                let mut hash = DefaultHasher::new();
                file.path.hash(&mut hash);
                let handle = format!("{:016x}", hash.finish());
                navigation.files.insert(handle.clone(), index);
                format!("/?note={handle}")
            };
            let note_tags: Arc<_> = parsed.filetags.clone().into();
            let mut title_match = title.clone();
            for alias in &parsed.aliases {
                title_match.push('\n');
                title_match.push_str(alias);
            }
            let title: Arc<str> = title.into();
            let href: Arc<str> = href.into();
            let mut location = SearchLocation {
                title: Arc::clone(&title),
                href: Arc::clone(&href),
                context: "".into(),
                tags: Arc::clone(&note_tags),
                note: Arc::clone(&href),
                source: None,
                level: None,
            };
            navigation.add_entry(&location, "Note", &title_match, &parsed.uuids);
            let mut heading_stack: Vec<(usize, &str)> = Vec::new();
            let mut graph_parents: Vec<(usize, &str)> = Vec::new();
            let mut start = 1;
            let mut lines = raw.lines();
            if let Some(primary) = primary {
                navigation.add_links(primary, &parsed.outgoing);
            }
            let inherited = inherited_heading_tags(&parsed.headings);
            for (heading, inherited) in parsed.headings.iter().zip(inherited) {
                let chunk = lines
                    .by_ref()
                    .take(heading.line_number.saturating_sub(start));
                navigation.add_passages(chunk, &location);
                lines.next();
                start = heading.line_number + 1;
                heading_stack.retain(|(level, _)| *level < heading.level);
                graph_parents.retain(|(level, _)| *level < heading.level);
                heading_stack.push((heading.level, heading.title.as_str()));
                let heading_id = heading.uuid.as_ref().filter(|id| {
                    primary
                        .is_some_and(|primary| graph.primary_uuid_for_heading(id) == Some(primary))
                });
                location.href = heading_id
                    .map_or_else(
                        || section_href(&href, heading.line_number, generation),
                        |id| note_href(id),
                    )
                    .into();
                location.title = Arc::from(heading.title.as_str());
                location.level = Some(heading.level);
                let tags = note_tags
                    .iter()
                    .cloned()
                    .chain(inherited.iter().cloned())
                    .collect::<Vec<_>>();
                location.tags = tags.into();
                location.context = std::iter::once(title.as_ref())
                    .chain(
                        heading_stack[..heading_stack.len() - 1]
                            .iter()
                            .map(|(_, name)| *name),
                    )
                    .collect::<Vec<_>>()
                    .join(" / ")
                    .into();
                navigation.add_entry(&location, "Heading", &heading.title, &[]);
                if let Some(id) = heading_id {
                    if let Some(parent) = graph_parents
                        .last()
                        .map(|(_, id)| *id)
                        .or_else(|| primary.map(|id| id.as_str()))
                    {
                        navigation.add_edge(parent, id, true);
                    }
                    graph_parents.push((heading.level, id.as_str()));
                }
                if let Some(source) = graph_parents
                    .last()
                    .map(|(_, id)| *id)
                    .or_else(|| primary.map(|id| id.as_str()))
                {
                    navigation.add_links(source, &heading.outgoing);
                }
            }
            navigation.add_passages(lines, &location);
        }
        navigation
    }

    pub(crate) fn for_project(project: &Project, generation: u64) -> Self {
        let mut navigation = Self {
            generation,
            ..Self::default()
        };
        let sources: BTreeSet<_> = project
            .documents
            .values()
            .filter_map(|doc| doc.linked_source.as_deref())
            .collect();
        let show_sources = sources.len() > 1;
        for document in project.documents.values() {
            navigation
                .indices
                .insert(document.id.clone(), navigation.nodes.len());
            let base: Arc<str> = project::href(&document.id).into();
            let relative = document
                .linked_source
                .as_ref()
                .and_then(|source| document.id.strip_prefix(source)?.strip_prefix(':'))
                .unwrap_or(&document.id);
            let source = document.linked_source.as_ref().filter(|_| show_sources);
            let daily = document.format == Format::Org
                && Path::new(relative).parent().is_some_and(|path| {
                    path.components().any(|component| {
                        matches!(component.as_os_str().to_str(), Some("daily" | "dailies"))
                    })
                });
            navigation.nodes.push(GraphNode {
                id: document.id.clone(),
                href: base.to_string(),
                title: document.title.clone(),
                source: source.cloned(),
                parent: None,
                daily,
                bibliography_only: document.bibliography_only,
                index_only: document.index_only,
                unindexed_title: document.unindexed_title.clone(),
            });
            let note_tags: Arc<[_]> = document
                .org()
                .map_or_else(Vec::new, |parsed| parsed.filetags.clone())
                .into();
            let mut location = SearchLocation {
                title: Arc::from(document.title.as_str()),
                href: Arc::clone(&base),
                context: Arc::from(document.id.as_str()),
                source: source.map(|name| Arc::from(name.as_str())),
                tags: Arc::clone(&note_tags),
                note: Arc::clone(&base),
                level: None,
            };
            let mut searchable = format!("{}\n{}", document.title, document.id);
            let mut org_headings = document
                .org()
                .into_iter()
                .flat_map(|parsed| {
                    parsed
                        .headings
                        .iter()
                        .zip(inherited_heading_tags(&parsed.headings))
                })
                .peekable();
            if let Some(parsed) = document.org() {
                for alias in &parsed.aliases {
                    searchable.push('\n');
                    searchable.push_str(alias);
                }
            }
            navigation.add_entry(
                &location,
                "Note",
                &searchable,
                document.org().map_or(&[], |parsed| parsed.uuids.as_slice()),
            );
            let mut start = 1;
            let mut lines = document.content.lines();
            let mut parents: Vec<(usize, &str, Option<String>)> = Vec::new();
            for section in &document.sections {
                let chunk = lines.by_ref().take(section.line.saturating_sub(start));
                navigation.add_passages(chunk, &location);
                lines.next();
                start = section.line + 1;
                parents.truncate(parents.partition_point(|(level, _, _)| *level < section.level));
                location.title = Arc::from(section.title.as_str());
                location.href = section_href(&base, section.line, generation).into();
                location.context = std::iter::once(document.id.as_str())
                    .chain(parents.iter().map(|(_, title, _)| *title))
                    .collect::<Vec<_>>()
                    .join(" / ")
                    .into();
                location.level = Some(section.level);
                let mut graph_id = None;
                if let Some((heading, inherited)) =
                    org_headings.next_if(|(heading, _)| heading.line_number == section.line)
                {
                    location.tags = note_tags
                        .iter()
                        .cloned()
                        .chain(inherited.iter().cloned())
                        .collect::<Vec<_>>()
                        .into();
                    if heading.uuid.is_some() {
                        let id = format!("{}#h-{}", document.id, section.line);
                        let parent = parents
                            .iter()
                            .rev()
                            .find_map(|(_, _, id)| id.as_deref())
                            .unwrap_or(&document.id);
                        navigation
                            .indices
                            .insert(id.clone(), navigation.nodes.len());
                        navigation.nodes.push(GraphNode {
                            id: id.clone(),
                            href: location.href.to_string(),
                            title: section.title.clone(),
                            source: source.cloned(),
                            parent: Some(parent.to_owned()),
                            daily,
                            bibliography_only: document.bibliography_only,
                            index_only: false,
                            unindexed_title: None,
                        });
                        navigation.add_edge(parent, &id, true);
                        graph_id = Some(id);
                    }
                }
                navigation.add_entry(&location, "Heading", &section.title, &[]);
                parents.push((section.level, &section.title, graph_id));
            }
            if document.format == Format::Text {
                for (index, line) in lines
                    .enumerate()
                    .filter(|(_, line)| !line.trim().is_empty())
                {
                    location.href = section_href(&base, index + 1, generation).into();
                    navigation.add_entry(&location, "Text", line, &[]);
                }
            } else {
                navigation.add_passages(lines, &location);
            }
        }
        for relation in &project.relations {
            navigation.edges.insert(Edge {
                source: navigation.indices[&relation.source],
                target: navigation.indices[&relation.target],
                containment: false,
                kind: Some(relation.kind),
            });
        }
        navigation
    }

    pub(super) fn file_index(&self, handle: &str) -> Option<usize> {
        self.files.get(handle).copied()
    }

    pub(super) fn path_index(&self, path: &Path) -> Option<usize> {
        self.by_path.get(path).copied()
    }

    fn add_links(&mut self, source: &str, links: &[Link]) {
        for link in links {
            if let Link::Internal(target) = link {
                self.add_edge(source, target, false);
            }
        }
    }

    fn add_edge(&mut self, source: &str, target: &str, containment: bool) {
        if let (Some(&source), Some(&target)) = (self.indices.get(source), self.indices.get(target))
        {
            self.edges.insert(Edge {
                source,
                target,
                containment,
                kind: None,
            });
        }
    }

    fn add_entry(
        &mut self,
        location: &SearchLocation,
        kind: &'static str,
        searchable: &str,
        note_ids: &[NoteId],
    ) {
        for tag in location.tags.iter() {
            self.tags.entry(tag.clone()).or_insert_with(|| Destination {
                title: format!("#{tag}").into(),
                href: "".into(),
                kind: "Tag",
                source: None,
                context: "".into(),
                level: None,
            });
        }
        let text = searchable.to_lowercase();
        let original = (text != searchable).then(|| searchable.to_owned());
        self.entries.push(Entry {
            destination: Destination {
                title: Arc::clone(&location.title),
                href: Arc::clone(&location.href),
                kind,
                context: Arc::clone(&location.context),
                source: location.source.clone(),
                level: location.level,
            },
            text,
            original,
            note_ids: note_ids.into(),
            tags: Arc::clone(&location.tags),
            note: Arc::clone(&location.note),
        });
    }

    fn add_passages<'a>(
        &mut self,
        lines: impl Iterator<Item = &'a str>,
        location: &SearchLocation,
    ) {
        let mut passage = String::new();
        let mut drawer = false;
        for line in lines {
            let line = line.trim();
            if line.eq_ignore_ascii_case(":PROPERTIES:") || line.eq_ignore_ascii_case(":LOGBOOK:") {
                drawer = true;
            }
            if drawer {
                if line.eq_ignore_ascii_case(":END:") {
                    drawer = false;
                }
                continue;
            }
            if line.is_empty() && !passage.is_empty() {
                self.add_entry(location, "Text", &strip_org_emphasis(&passage), &[]);
                passage.clear();
            }
            if !line.starts_with("#+") && !line.is_empty() {
                if !passage.is_empty() {
                    passage.push(' ');
                }
                passage.push_str(&strip_org_links(line));
            }
        }
        if !passage.trim().is_empty() {
            self.add_entry(location, "Text", &strip_org_emphasis(&passage), &[]);
        }
    }

    pub(super) fn graph(&self) -> GraphView<'_> {
        GraphView {
            generation: self.generation,
            nodes: &self.nodes,
            edges: &self.edges,
        }
    }

    pub(super) fn sources(&self) -> BTreeSet<&str> {
        self.nodes
            .iter()
            .filter_map(|node| node.source.as_deref())
            .collect()
    }

    pub(super) fn search(
        &self,
        input: &str,
        scope: &str,
        note: Option<&str>,
        source: Option<&str>,
        limit: usize,
    ) -> Vec<SearchMatch<'_>> {
        let query = Query::parse(input);
        let full_text = query
            .terms
            .iter()
            .map(|(term, _)| term.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let whole_words = query.terms.len() > 1;
        let browse =
            input.trim().is_empty() && (scope != "All" || note.is_some() || source.is_some());
        let mut scored = Vec::new();
        if matches!(scope, "All" | "Tags") && note.is_none() && source.is_none() {
            let candidate = if scope == "Tags" || query.tags.is_empty() {
                Some(input.trim().trim_start_matches('#'))
            } else if input.ends_with(char::is_whitespace) {
                None
            } else {
                input
                    .split_whitespace()
                    .last()
                    .and_then(|word| word.strip_prefix('#'))
            };
            if let Some(candidate) = candidate {
                let candidate = query.search_text(candidate);
                for (name, tag) in &self.tags {
                    let name = query.search_text(name);
                    if (scope == "Tags" || !candidate.is_empty())
                        && name.starts_with(candidate.as_ref())
                    {
                        let rank = if name == candidate { 3 } else { 10 };
                        scored.push((rank, tag, "", None));
                    }
                }
            }
        }
        if scope != "Tags" && (browse || !query.terms.is_empty() || !query.tags.is_empty()) {
            for entry in &self.entries {
                if note.is_some_and(|note| entry.note.as_ref() != note)
                    || source.is_some_and(|name| entry.destination.source.as_deref() != Some(name))
                    || !query.tags.iter().all(|tag| {
                        entry
                            .tags
                            .iter()
                            .any(|name| name == tag || query.search_text(name) == tag.as_str())
                    })
                    || (scope != "All" && entry.destination.kind != scope)
                    || query
                        .kind
                        .is_some_and(|kind| entry.destination.kind != kind)
                    || (query.terms.is_empty() && entry.destination.kind == "Text" && !browse)
                {
                    continue;
                }
                if !full_text.is_empty()
                    && entry
                        .note_ids
                        .iter()
                        .any(|id| id.as_str().eq_ignore_ascii_case(&full_text))
                {
                    scored.push((0, &entry.destination, entry.text.as_str(), None));
                    continue;
                }
                let is_text = entry.destination.kind == "Text";
                let score = if is_text {
                    40
                } else if entry.destination.kind == "Heading" {
                    4
                } else {
                    0
                };
                let original = entry.original.as_deref().unwrap_or(&entry.text);
                let searchable = if query.case_sensitive {
                    original
                } else {
                    &entry.text
                };
                let rank = searchable
                    .lines()
                    .filter_map(|text| {
                        let rank =
                            query
                                .terms
                                .iter()
                                .try_fold(score, |score, (term, phrase)| {
                                    match_rank(
                                        text,
                                        term,
                                        *phrase,
                                        whole_words,
                                        !query.case_sensitive,
                                    )
                                    .map(|rank| score + rank)
                                })?;
                        Some((rank, text))
                    })
                    .min_by_key(|(rank, _)| *rank);
                if let Some((mut rank, text)) = rank {
                    if entry.destination.kind == "Note"
                        && searchable.lines().any(|title| title == full_text)
                    {
                        rank = 0;
                    }
                    let passage = is_text.then_some(original);
                    // Rank zero is reserved for exact note IDs.
                    scored.push((rank + 1, &entry.destination, text, passage));
                }
            }
        }
        scored.sort_unstable_by(|a, b| {
            (a.0, &a.1.title, &a.1.href, a.2).cmp(&(b.0, &b.1.title, &b.1.href, b.2))
        });
        let mut passages = HashMap::new();
        if !query.terms.is_empty() {
            for (_, destination, text, passage) in &scored {
                if let Some(passage) = passage {
                    passages
                        .entry(&destination.href)
                        .or_insert((*text, *passage));
                }
            }
        }
        let mut seen = BTreeSet::new();
        scored
            .into_iter()
            .filter(|(_, destination, _, _)| {
                let key = if destination.kind == "Tag" {
                    &destination.title
                } else {
                    &destination.href
                };
                seen.insert(key)
            })
            .take(limit)
            .map(|(_, destination, text, _)| {
                let mut highlights = query.highlights(text);
                let excerpt =
                    passages
                        .get(&destination.href)
                        .map_or_else(Vec::new, |(text, original)| {
                            let passage_highlights = query.highlights(text);
                            let excerpt =
                                excerpt(original, text, &passage_highlights, query.case_sensitive);
                            for highlight in passage_highlights {
                                if !highlights
                                    .iter()
                                    .any(|existing| existing.value == highlight.value)
                                {
                                    highlights.push(highlight);
                                }
                            }
                            excerpt
                        });
                SearchMatch {
                    destination,
                    excerpt,
                    highlights,
                    case_sensitive: query.case_sensitive,
                }
            })
            .collect()
    }
}

#[derive(Default)]
struct Query {
    terms: Vec<(String, bool)>,
    tags: Vec<String>,
    kind: Option<&'static str>,
    case_sensitive: bool,
}

impl Query {
    fn search_text<'a>(&self, text: &'a str) -> Cow<'a, str> {
        if self.case_sensitive {
            Cow::Borrowed(text)
        } else {
            Cow::Owned(text.to_lowercase())
        }
    }

    fn highlights(&self, text: &str) -> Vec<Highlight> {
        self.terms
            .iter()
            .map(|(term, phrase)| {
                let whole_word = !phrase && (self.terms.len() > 1 || term.starts_with('@'));
                if !self.case_sensitive
                    && !phrase
                    && !whole_word
                    && !text.contains(term)
                    && term.chars().count() >= 4
                    && let Some(word) = text
                        .split(|ch| !word_character(ch))
                        .find(|word| one_edit(word, term))
                {
                    return Highlight {
                        value: word.to_owned(),
                        whole_word: true,
                    };
                }
                Highlight {
                    value: term.clone(),
                    whole_word,
                }
            })
            .collect()
    }

    fn parse(input: &str) -> Self {
        let mut query = Self {
            case_sensitive: input.chars().any(char::is_uppercase),
            ..Self::default()
        };
        let mut term = String::new();
        let mut quoted = false;
        let mut phrase = false;
        let mut literal = false;
        let mut escaped = false;
        for ch in input.chars().chain(std::iter::once(' ')) {
            if escaped {
                term.push(ch);
                escaped = false;
            } else if ch == '\\' {
                literal |= term.is_empty();
                escaped = true;
            } else if ch == '"' {
                literal |= term.is_empty();
                quoted = !quoted;
                phrase = true;
            } else if ch.is_whitespace() && !quoted {
                query.push(&term, phrase, literal);
                term.clear();
                phrase = false;
                literal = false;
            } else {
                term.push(ch);
            }
        }
        query.push(term.trim_end(), phrase, literal);
        query
    }

    fn push(&mut self, term: &str, phrase: bool, literal: bool) {
        if term.is_empty() {
            return;
        }
        if !literal {
            if let Some(tag) = term.strip_prefix('#').filter(|tag| !tag.is_empty()) {
                self.tags.push(self.search_text(tag).into_owned());
                return;
            }
            for (prefix, kind) in [
                ("title:", "Note"),
                ("heading:", "Heading"),
                ("text:", "Text"),
            ] {
                if let Some(term) = term.strip_prefix(prefix) {
                    self.kind = Some(kind);
                    self.push(term, phrase, true);
                    return;
                }
            }
        }
        self.terms
            .push((self.search_text(term).into_owned(), phrase));
    }
}

fn match_rank(
    text: &str,
    term: &str,
    phrase: bool,
    whole_words: bool,
    fuzzy: bool,
) -> Option<usize> {
    if text == term {
        return Some(0);
    }
    if phrase {
        return text.contains(term).then_some(3);
    }
    if whole_words || term.starts_with('@') {
        return occurrences(text, term, true).next().map(|_| 2);
    }
    if text.starts_with(term) {
        return Some(1);
    }
    if text.contains(term) {
        return Some(3);
    }
    if fuzzy
        && term.chars().count() >= 4
        && text
            .split(|ch| !word_character(ch))
            .any(|word| one_edit(word, term))
    {
        return Some(17);
    }
    None
}

fn occurrences<'a>(
    text: &'a str,
    term: &'a str,
    whole_word: bool,
) -> impl Iterator<Item = Range<usize>> + 'a {
    text.match_indices(term)
        .filter_map(move |(start, matched)| {
            let end = start + matched.len();
            (!whole_word
                || (!text[..start].ends_with(word_character)
                    && !text[end..].starts_with(word_character)))
            .then_some(start..end)
        })
}

fn excerpt(
    text: &str,
    searchable: &str,
    terms: &[Highlight],
    case_sensitive: bool,
) -> Vec<ExcerptPart> {
    let chars: Vec<_> = text.chars().collect();
    let mut offsets = Vec::new();
    for (index, ch) in chars.iter().enumerate() {
        let width = if case_sensitive {
            ch.len_utf8()
        } else {
            ch.to_lowercase().map(char::len_utf8).sum()
        };
        offsets.extend(std::iter::repeat_n(index, width));
    }
    let mut hits = Vec::new();
    for (index, term) in terms.iter().enumerate() {
        hits.extend(
            occurrences(searchable, &term.value, term.whole_word)
                .map(|range| (offsets[range.start]..offsets[range.end - 1] + 1, index)),
        );
    }
    hits.sort_unstable_by_key(|(range, _)| range.start);

    // The nearest spelling of each term identifies the excerpt even when
    // common words occur earlier in the paragraph.
    let mut recent = vec![None; terms.len()];
    let mut best = Vec::new();
    let mut best_width = usize::MAX;
    for (range, term) in &hits {
        recent[*term] = Some(range);
        let Some(start) = recent.iter().try_fold(usize::MAX, |start, hit| {
            Some(start.min(hit.as_ref()?.start))
        }) else {
            continue;
        };
        let end = recent
            .iter()
            .flatten()
            .map(|hit| hit.end)
            .max()
            .unwrap_or(start);
        let width = end - start;
        if width < best_width {
            best_width = width;
            best = recent.iter().flatten().map(|hit| (*hit).clone()).collect();
        }
    }

    const SURROUNDING: usize = 28;
    let fragments = merge_ranges(
        best.into_iter()
            .map(|range| {
                let mut start = range.start.saturating_sub(SURROUNDING);
                let mut end = (range.end + SURROUNDING).min(chars.len());
                while start > 0 && start < range.start && word_character(chars[start - 1]) {
                    start += 1;
                }
                while end < chars.len() && end > range.end && word_character(chars[end]) {
                    end -= 1;
                }
                start..end
            })
            .collect(),
    );
    let mut parts = Vec::new();
    let mut previous_end = 0;
    for fragment in fragments {
        if fragment.start > previous_end {
            parts.push(ExcerptPart {
                text: if previous_end == 0 {
                    "…".into()
                } else {
                    " … ".into()
                },
                matched: false,
            });
        }
        let highlights = merge_ranges(
            hits.iter()
                .map(|(range, _)| range)
                .filter(|range| range.start >= fragment.start && range.end <= fragment.end)
                .cloned()
                .collect(),
        );
        let mut offset = fragment.start;
        for matched in highlights {
            if offset < matched.start {
                parts.push(ExcerptPart {
                    text: chars[offset..matched.start].iter().collect(),
                    matched: false,
                });
            }
            parts.push(ExcerptPart {
                text: chars[matched.clone()].iter().collect(),
                matched: true,
            });
            offset = matched.end;
        }
        if offset < fragment.end {
            parts.push(ExcerptPart {
                text: chars[offset..fragment.end].iter().collect(),
                matched: false,
            });
        }
        previous_end = fragment.end;
    }
    if previous_end > 0 && previous_end < chars.len() {
        parts.push(ExcerptPart {
            text: "…".into(),
            matched: false,
        });
    }
    parts
}

fn merge_ranges(mut ranges: Vec<Range<usize>>) -> Vec<Range<usize>> {
    ranges.sort_unstable_by_key(|range| range.start);
    let mut merged: Vec<Range<usize>> = Vec::new();
    for range in ranges {
        if let Some(last) = merged.last_mut().filter(|last| range.start <= last.end) {
            last.end = last.end.max(range.end);
        } else {
            merged.push(range);
        }
    }
    merged
}

fn word_character(ch: char) -> bool {
    ch.is_alphanumeric() || matches!(ch, '+' | '_' | '#')
}

fn one_edit(a: &str, b: &str) -> bool {
    let mut left = a.chars().peekable();
    let mut right = b.chars().peekable();
    while left.peek().is_some() && left.peek() == right.peek() {
        left.next();
        right.next();
    }
    match (left.next(), right.next()) {
        (None, None) => true,
        (None, Some(_)) => right.next().is_none(),
        (Some(_), None) => left.next().is_none(),
        (Some(a), Some(b)) => {
            left.clone().eq(right.clone())
                || left.clone().eq(std::iter::once(b).chain(right.clone()))
                || right.clone().eq(std::iter::once(a).chain(left.clone()))
                || (left.next() == Some(b) && right.next() == Some(a) && left.eq(right))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Query, excerpt, match_rank, one_edit};

    #[test]
    fn parses_quoted_fields_and_literal_prefixes() {
        let query = Query::parse(r#"#Network text:"routing table" \#literal https://example.com"#);
        assert_eq!(query.tags, ["Network"]);
        assert_eq!(query.kind, Some("Text"));
        assert_eq!(
            query.terms,
            [
                ("routing table".into(), true),
                ("#literal".into(), false),
                ("https://example.com".into(), false)
            ]
        );
    }

    #[test]
    fn ranks_exact_names_and_handles_unicode_and_transpositions() {
        assert!(
            match_rank("routing", "routing", false, false, true)
                < match_rank("routing cache", "routing", false, false, true)
        );
        assert!(!one_edit("tunnel", "tun nn el"));
        assert!(one_edit("buffer", "bufefr"));
        assert!(one_edit("балтика", "балитка"));
        assert!(!one_edit("routing", "ratting"));
        assert_eq!(
            match_rank("firewall and proxy", "wall", false, true, true),
            None
        );
        assert!(match_rank("the *engine* checks", "engine", false, true, true).is_some());
        assert!(match_rank("pour la révision", "révision", false, true, true).is_some());
        assert_eq!(match_rank("@notess", "@notes", false, false, true), None);
    }

    #[test]
    fn excerpt_preserves_case_and_omits_gaps_between_distant_matches() {
        let text = format!(
            "Révision begins {} and ends at 接続.",
            "with more detail ".repeat(12)
        );
        let query = Query::parse("révision 接続");
        let searchable = text.to_lowercase();
        let parts = excerpt(&text, &searchable, &query.highlights(&searchable), false);
        assert_eq!(
            parts
                .iter()
                .filter(|part| part.matched)
                .map(|part| part.text.as_str())
                .collect::<Vec<_>>(),
            ["Révision", "接続"]
        );
        assert!(parts.iter().any(|part| part.text == " … "));
        assert!(parts.iter().map(|part| part.text.len()).sum::<usize>() < text.len() / 2);
    }
}
