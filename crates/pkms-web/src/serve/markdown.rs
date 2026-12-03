use pulldown_cmark::{Event, Options, Parser, Tag, TagEnd};
use std::collections::BTreeMap;

#[derive(Clone, Copy)]
pub(super) enum Mode {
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
pub(super) struct MarkdownHeading {
    pub(super) level: usize,
    pub(super) line_number: usize,
    pub(super) title: String,
    pub(super) explicit_id: Option<String>,
}

pub(super) struct ProjectMetadata {
    pub(super) headings: Vec<MarkdownHeading>,
    pub(super) declarations: BTreeMap<String, usize>,
}

pub(super) fn project_metadata(content: &str) -> ProjectMetadata {
    let mut declarations = BTreeMap::new();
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
    });
    ProjectMetadata {
        headings,
        declarations,
    }
}

/// Collect headings while passing source events through to the caller. The line
/// number passed to the visitor is the start of the most recent heading.
pub(super) fn scan<'a>(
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

pub(super) fn declares_standalone_target(content: &str, target: &str) -> bool {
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
