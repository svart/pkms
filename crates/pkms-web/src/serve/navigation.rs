use super::inline::percent_encode;
use pkms_org::graph::Graph;
use pkms_org::parser::{Link, inherited_heading_tags, strip_org_links};
use serde::Serialize;
use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::hash::{DefaultHasher, Hash, Hasher};
use std::path::Path;
use std::sync::Arc;

#[derive(Serialize)]
pub(super) struct Destination {
    pub title: Arc<str>,
    pub href: Arc<str>,
    pub kind: &'static str,
    pub context: Arc<str>,
}

struct SearchLocation {
    title: Arc<str>,
    href: Arc<str>,
    context: Arc<str>,
    tags: Arc<[String]>,
    note: Arc<str>,
}

struct Entry {
    destination: Destination,
    text: String,
    tags: Arc<[String]>,
    note: Arc<str>,
    snippet: Option<String>,
}

#[derive(Serialize)]
pub(super) struct Match<'a> {
    #[serde(flatten)]
    destination: &'a Destination,
    snippet: &'a str,
    highlights: Vec<(usize, usize)>,
}

#[derive(Serialize)]
struct GraphNode {
    id: String,
    href: String,
    title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent: Option<String>,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    daily: bool,
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize)]
struct Edge {
    source: usize,
    target: usize,
    containment: bool,
}

#[derive(Serialize)]
pub(super) struct GraphView<'a> {
    generation: u64,
    nodes: &'a [GraphNode],
    edges: &'a BTreeSet<Edge>,
}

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
            files: HashMap::new(),
            by_path: HashMap::new(),
            entries: Vec::new(),
            tags: BTreeMap::new(),
            nodes: Vec::new(),
            indices: HashMap::new(),
            edges: BTreeSet::new(),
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
            let note_tags: Arc<_> = parsed
                .filetags
                .iter()
                .map(|tag| tag.to_lowercase())
                .collect::<Vec<_>>()
                .into();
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
            };
            navigation.add_entry(&location, "Note", &title_match, &title);
            location.context = Arc::clone(&title);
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
                let tags = note_tags
                    .iter()
                    .cloned()
                    .chain(inherited.iter().map(|tag| tag.to_lowercase()))
                    .collect::<Vec<_>>();
                location.tags = tags.clone().into();
                location.context = std::iter::once(title.as_ref())
                    .chain(heading_stack.iter().map(|(_, name)| *name))
                    .collect::<Vec<_>>()
                    .join(" / ")
                    .into();
                navigation.add_entry(
                    &location,
                    "Heading",
                    &heading.title,
                    &Arc::from(heading.title.as_str()),
                );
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
            });
        }
    }

    fn add_entry(
        &mut self,
        location: &SearchLocation,
        kind: &'static str,
        searchable: &str,
        title: &Arc<str>,
    ) {
        for tag in location.tags.iter() {
            self.tags.entry(tag.clone()).or_insert_with(|| Destination {
                title: format!("#{tag}").into(),
                href: "".into(),
                kind: "Tag",
                context: "".into(),
            });
        }
        let text = searchable.to_lowercase();
        let snippet = (kind == "Text" && text != searchable).then(|| searchable.to_owned());
        self.entries.push(Entry {
            destination: Destination {
                title: Arc::clone(title),
                href: Arc::clone(&location.href),
                kind,
                context: Arc::clone(&location.context),
            },
            text,
            tags: Arc::clone(&location.tags),
            note: Arc::clone(&location.note),
            snippet,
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
            if (line.is_empty() || passage.len() >= 480) && !passage.is_empty() {
                self.add_entry(location, "Text", &passage, &location.title);
                passage.clear();
            }
            if !line.starts_with("#+") && !line.is_empty() {
                let line = strip_org_links(line);
                for ch in line.chars() {
                    if passage.len() >= 900 {
                        self.add_entry(location, "Text", &passage, &location.title);
                        passage.clear();
                    }
                    passage.push(ch);
                }
                passage.push(' ');
            }
        }
        if !passage.trim().is_empty() {
            self.add_entry(location, "Text", &passage, &location.title);
        }
    }

    pub(super) fn graph(&self) -> GraphView<'_> {
        GraphView {
            generation: self.generation,
            nodes: &self.nodes,
            edges: &self.edges,
        }
    }

    pub(super) fn search(
        &self,
        input: &str,
        scope: &str,
        note: Option<&str>,
        limit: usize,
    ) -> Vec<Match<'_>> {
        let query = Query::parse(input);
        let full_text = query
            .terms
            .iter()
            .map(|(term, _)| term.as_str())
            .collect::<Vec<_>>()
            .join(" ");
        let mut scored = Vec::new();
        if matches!(scope, "All" | "Tags") && note.is_none() {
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
                let candidate = candidate.to_lowercase();
                for (name, tag) in &self.tags {
                    if (scope == "Tags" || !candidate.is_empty()) && name.starts_with(&candidate) {
                        let rank = if name == &candidate { 3 } else { 10 };
                        scored.push((rank, tag, "", ""));
                    }
                }
            }
        }
        if scope != "Tags" && (!query.terms.is_empty() || !query.tags.is_empty()) {
            for entry in &self.entries {
                if note.is_some_and(|note| entry.note.as_ref() != note)
                    || !query.tags.iter().all(|tag| entry.tags.contains(tag))
                    || (scope != "All" && entry.destination.kind != scope)
                    || query
                        .kind
                        .is_some_and(|kind| entry.destination.kind != kind)
                    || (query.terms.is_empty() && entry.destination.kind == "Text")
                {
                    continue;
                }
                let is_text = entry.destination.kind == "Text";
                let mut score = if is_text {
                    40
                } else if entry.destination.kind == "Heading" {
                    4
                } else {
                    0
                };
                let matched = query.terms.iter().all(|(term, phrase)| {
                    let Some(rank) = match_rank(&entry.text, term, *phrase, is_text) else {
                        return false;
                    };
                    score += rank;
                    true
                });
                if matched {
                    if entry.destination.kind == "Note"
                        && entry.text.lines().any(|title| title == full_text)
                    {
                        score = 0;
                    }
                    scored.push((
                        score,
                        &entry.destination,
                        if is_text {
                            entry.snippet.as_deref().unwrap_or(&entry.text)
                        } else {
                            ""
                        },
                        entry.note.as_ref(),
                    ));
                }
            }
        }
        scored.sort_unstable_by(|a, b| {
            (a.0, &a.1.title, &a.1.href, a.2).cmp(&(b.0, &b.1.title, &b.1.href, b.2))
        });
        let mut seen = BTreeSet::new();
        let mut body_counts = HashMap::new();
        let body_destinations: BTreeSet<_> = scored
            .iter()
            .filter(|row| row.1.kind == "Text")
            .map(|row| row.1.href.as_ref())
            .collect();
        let reserve = if scope == "All" && query.kind.is_none() {
            body_destinations.len().min(limit / 4)
        } else {
            0
        };
        let mut metadata_count = 0;
        scored
            .into_iter()
            .filter_map(|(_, destination, snippet, note_href)| {
                if destination.kind == "Text" {
                    let count = body_counts.entry(note_href).or_insert(0);
                    if (*count >= 3 && note.is_none()) || !seen.insert(("Text", &destination.href))
                    {
                        return None;
                    }
                    *count += 1;
                } else {
                    if metadata_count >= limit - reserve {
                        return None;
                    }
                    metadata_count += 1;
                }
                let snippet = snippet.trim();
                Some(Match {
                    destination,
                    snippet,
                    highlights: highlight_ranges(snippet, &query.terms),
                })
            })
            .take(limit)
            .collect()
    }
}

fn highlight_ranges(text: &str, terms: &[(String, bool)]) -> Vec<(usize, usize)> {
    let mut lower = String::new();
    let mut offsets = Vec::new();
    for (i, ch) in text.chars().enumerate() {
        for folded in ch.to_lowercase() {
            lower.push(folded);
            offsets.extend(std::iter::repeat_n(i, folded.len_utf8()));
        }
    }
    offsets.push(text.chars().count());
    let mut ranges = Vec::new();
    for (term, phrase) in terms {
        let previous = ranges.len();
        for (start, matched) in lower.match_indices(term) {
            ranges.push((offsets[start], offsets[start + matched.len() - 1] + 1));
        }
        if !phrase && ranges.len() == previous && term.chars().count() >= 4 {
            let mut start = 0;
            for (end, ch) in lower
                .char_indices()
                .chain(std::iter::once((lower.len(), ' ')))
            {
                if !word_character(ch) {
                    if end > start && one_edit(&lower[start..end], term) {
                        ranges.push((offsets[start], offsets[end - 1] + 1));
                    }
                    start = end + ch.len_utf8();
                }
            }
        }
    }
    ranges.sort_unstable();
    let mut accepted: Vec<(usize, usize)> = Vec::new();
    for (start, end) in ranges {
        if let Some(last) = accepted.last_mut().filter(|last| start <= last.1) {
            last.1 = last.1.max(end);
        } else {
            accepted.push((start, end));
        }
    }
    accepted
}

#[derive(Default)]
struct Query {
    terms: Vec<(String, bool)>,
    tags: Vec<String>,
    kind: Option<&'static str>,
}

impl Query {
    fn parse(input: &str) -> Self {
        let mut query = Self::default();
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
                self.tags.push(tag.to_lowercase());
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
        self.terms.push((term.to_lowercase(), phrase));
    }
}

fn match_rank(text: &str, term: &str, phrase: bool, body: bool) -> Option<usize> {
    if text.split('\n').any(|line| line == term) {
        return Some(0);
    }
    if text.split('\n').any(|line| line.starts_with(term)) && !body {
        return Some(1);
    }
    let substring = text.contains(term);
    if phrase || body && substring {
        return substring.then_some(3);
    }
    let words = || {
        text.split(|ch: char| !word_character(ch))
            .filter(|word| !word.is_empty())
    };
    if !body {
        if words().any(|word| word.starts_with(term)) {
            return Some(2);
        }
        let mut chars = term.chars();
        let mut expected = chars.next();
        for ch in words().filter_map(|word| word.chars().next()) {
            if expected == Some(ch) {
                expected = chars.next();
            }
        }
        if expected.is_none() {
            return Some(4);
        }
        if substring {
            return Some(6);
        }
        let mut chars = term.chars();
        let mut expected = chars.next();
        for ch in text.chars() {
            if expected == Some(ch) {
                expected = chars.next();
            }
            if expected.is_none() {
                return Some(12);
            }
        }
    }
    if term.chars().count() >= 4 && words().any(|word| one_edit(word, term)) {
        return Some(17);
    }
    None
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
    use super::{Query, highlight_ranges, match_rank, one_edit};

    #[test]
    fn parses_quoted_fields_and_literal_prefixes() {
        let query = Query::parse(r#"#Network text:"routing table" \#literal https://example.com"#);
        assert_eq!(query.tags, ["network"]);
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
            match_rank("routing", "routing", false, false)
                < match_rank("routing cache", "routing", false, false)
        );
        assert!(!one_edit("tunnel", "tun nn el"));
        assert!(one_edit("buffer", "bufefr"));
        assert!(one_edit("балтика", "балитка"));
        assert!(!one_edit("routing", "ratting"));
        assert_eq!(
            highlight_ranges(
                "C++ 和 İstanbul",
                &[("c++".into(), false), ("和".into(), false)]
            ),
            [(0, 3), (4, 5)]
        );
    }
}
