use crate::{MarkdownHeading, Mode, anchors, scan};

/// Write a plain-text ATX heading that parses back to the supplied title.
pub fn heading(title: &str, level: usize) -> Option<String> {
    let title = title.trim();
    if title.is_empty() || title.contains(['\n', '\r']) || !(1..=6).contains(&level) {
        return None;
    }
    let mut text = "#".repeat(level);
    text.push(' ');
    for ch in title.chars() {
        if ch.is_ascii_punctuation() {
            text.push('\\');
        }
        text.push(ch);
    }
    Some(text)
}

/// Append a top-level section below the document title and preserve the
/// original source bytes. Return the parsed heading only when it was visible
/// to the parser, including when a previous block was left open.
pub fn append_section(content: &str, title: &str) -> Option<(String, MarkdownHeading, String)> {
    let eol = if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let mut next = content.to_owned();
    if !next.is_empty() && !next.ends_with('\n') {
        next.push_str(eol);
    }
    if !next.is_empty() {
        next.push_str(eol);
    }
    let line = next.bytes().filter(|byte| *byte == b'\n').count() + 1;
    next.push_str(&heading(title, 2)?);
    next.push_str(eol);
    let mut headings = scan(&next, Mode::Project, |_, _, _| {});
    let anchor = anchors(&headings).pop()?;
    let parsed = headings.pop()?;
    (parsed.line_number == line && parsed.title == title.trim()).then_some((next, parsed, anchor))
}

/// Byte ranges for top-level Markdown headings in document order. The range
/// includes the whole heading block, including a Setext underline.
pub fn heading_ranges(content: &str) -> Vec<std::ops::Range<usize>> {
    use pulldown_cmark::{Event, Parser, Tag};
    let mut depth = 0usize;
    let mut ranges = Vec::new();
    for (event, range) in Parser::new_ext(content, Mode::Project.options()).into_offset_iter() {
        match event {
            Event::Start(tag) => {
                if depth == 0 && matches!(tag, Tag::Heading { .. }) {
                    ranges.push(range);
                }
                depth += 1;
            }
            Event::End(_) => depth -= 1,
            _ => {}
        }
    }
    ranges
}
