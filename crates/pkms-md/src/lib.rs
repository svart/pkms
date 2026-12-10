use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::collections::{BTreeMap, BTreeSet};

pub mod edit;
pub mod links;

#[derive(Clone, Copy)]
pub enum Mode {
    Standalone,
    Project,
}

impl Mode {
    fn options(self) -> Options {
        let options = Options::ENABLE_FOOTNOTES
            | Options::ENABLE_STRIKETHROUGH
            | Options::ENABLE_TABLES
            | Options::ENABLE_TASKLISTS;
        match self {
            Self::Standalone => options,
            Self::Project => options | Options::ENABLE_HEADING_ATTRIBUTES,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MarkdownHeading {
    pub level: usize,
    pub line_number: usize,
    pub title: String,
    pub explicit_id: Option<String>,
}

/// Assign anchors to headings in source order. Explicit IDs reserve their
/// names before generated anchors are assigned.
pub fn anchors(headings: &[MarkdownHeading]) -> Vec<String> {
    let mut used: BTreeSet<_> = headings
        .iter()
        .filter_map(|heading| heading.explicit_id.clone())
        .collect();
    headings
        .iter()
        .map(|heading| {
            if let Some(id) = &heading.explicit_id {
                return id.clone();
            }
            let base: String = heading
                .title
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
                .collect();
            let base = if base.is_empty() {
                format!("h-{}", heading.line_number)
            } else {
                base
            };
            let mut anchor = base.clone();
            let mut duplicate = 0;
            while !used.insert(anchor.clone()) {
                duplicate += 1;
                anchor = format!("{base}-{duplicate}");
            }
            anchor
        })
        .collect()
}

pub struct ProjectMetadata {
    pub headings: Vec<MarkdownHeading>,
    pub declarations: BTreeMap<String, usize>,
    pub includes: BTreeMap<usize, String>,
}

pub fn project_metadata(content: &str) -> ProjectMetadata {
    let mut declarations = BTreeMap::new();
    let mut includes = BTreeMap::new();
    let mut code_block = false;
    let mut offset = 0;
    let mut line = 1;
    let headings = scan(content, Mode::Project, |event, _, start| {
        if let Some(target) = declared_target(&event) {
            line += content.as_bytes()[offset..start]
                .iter()
                .filter(|byte| **byte == b'\n')
                .count();
            offset = start;
            declarations.entry(target.to_owned()).or_insert(line);
        }
        match event {
            Event::Start(Tag::CodeBlock(_)) => code_block = true,
            Event::End(TagEnd::CodeBlock) => code_block = false,
            Event::Text(text) if !code_block && text.starts_with("{{") => {
                let before = &content[..start];
                let prefix = before.rsplit('\n').next().unwrap_or_default();
                if prefix.trim().is_empty()
                    && let Some(path) = full_file_include(&content[start..])
                {
                    let line = before.bytes().filter(|byte| *byte == b'\n').count() + 1;
                    includes.insert(line, path.to_owned());
                }
            }
            _ => {}
        }
    });
    ProjectMetadata {
        headings,
        declarations,
        includes,
    }
}

fn full_file_include(source: &str) -> Option<&str> {
    let directive = source
        .lines()
        .next()?
        .trim()
        .strip_prefix("{{")?
        .strip_suffix("}}")?
        .trim()
        .strip_prefix("#include")?;
    let path = directive.strip_prefix(char::is_whitespace)?.trim();
    (!path.is_empty() && !path.contains(':')).then_some(path)
}

/// Collect headings while passing source events through to the caller. The line
/// number passed to the visitor is the start of the most recent heading.
pub fn scan<'a>(
    content: &'a str,
    mode: Mode,
    mut visit: impl FnMut(Event<'a>, usize, usize),
) -> Vec<MarkdownHeading> {
    let mut headings = Vec::new();
    let mut current: Option<MarkdownHeading> = None;
    let mut last_heading_offset = 0;
    let mut heading_line = 1;
    for (event, range) in Parser::new_ext(content, mode.options()).into_offset_iter() {
        match &event {
            Event::Start(Tag::Heading { level, id, .. }) => {
                heading_line += content.as_bytes()[last_heading_offset..range.start]
                    .iter()
                    .filter(|byte| **byte == b'\n')
                    .count();
                last_heading_offset = range.start;
                current = Some(MarkdownHeading {
                    level: *level as usize,
                    line_number: heading_line,
                    title: String::new(),
                    explicit_id: id.as_deref().map(str::to_owned),
                });
            }
            Event::End(TagEnd::Heading(_)) => {
                if let Some(heading) = current.take() {
                    headings.push(heading);
                }
            }
            Event::Text(text) | Event::Code(text) => {
                if let Some(heading) = current.as_mut() {
                    heading.title.push_str(text);
                }
            }
            _ => {}
        }
        visit(event, heading_line, range.start);
    }
    headings
}

pub fn declares_standalone_target(content: &str, target: &str) -> bool {
    Parser::new_ext(content, Mode::Standalone.options())
        .any(|event| declared_target(&event) == Some(target))
}

fn declared_target<'a>(event: &'a Event<'_>) -> Option<&'a str> {
    match event {
        Event::Start(Tag::Link { dest_url, .. } | Tag::Image { dest_url, .. }) => {
            Some(dest_url.trim())
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{Mode, declares_standalone_target, project_metadata, scan};

    #[test]
    fn headings_and_reference_targets_keep_source_lines() {
        let content =
            "Intro\n\n## **API** `v2` {#api}\n\n[protocol][spec]\n\n[spec]: docs.md#protocol\n";
        let metadata = project_metadata(content);
        assert_eq!(metadata.headings.len(), 1);
        let heading = &metadata.headings[0];
        assert_eq!(heading.title, "API v2");
        assert_eq!(heading.level, 2);
        assert_eq!(heading.line_number, 3);
        assert_eq!(heading.explicit_id.as_deref(), Some("api"));
        assert_eq!(metadata.declarations["docs.md#protocol"], 5);
        assert!(declares_standalone_target(content, "docs.md#protocol"));
        assert_eq!(
            scan(content, Mode::Standalone, |_, _, _| {})[0].explicit_id,
            None
        );
    }
}
