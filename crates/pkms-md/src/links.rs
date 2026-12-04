use std::ops::Range;

use pulldown_cmark::{Event, LinkType, Parser, Tag};

use crate::Mode;

/// A parsed link or image and its source locations. Reference links point to
/// the shared definition's destination and retain their own occurrence span.
#[derive(Debug, PartialEq, Eq)]
pub struct Destination {
    pub target: String,
    pub occurrence: Range<usize>,
    pub destination: Option<Range<usize>>,
    pub definition: Option<Range<usize>>,
}

pub fn destinations(content: &str) -> Vec<Destination> {
    let mut parser = Parser::new_ext(content, Mode::Project.options()).into_offset_iter();
    let mut links = Vec::new();
    while let Some((event, occurrence)) = parser.next() {
        let Event::Start(
            Tag::Link {
                link_type,
                dest_url,
                id,
                ..
            }
            | Tag::Image {
                link_type,
                dest_url,
                id,
                ..
            },
        ) = event
        else {
            continue;
        };
        let definition = match link_type {
            LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut => {
                parser.reference_definitions().get(&id)
            }
            _ => None,
        };
        let raw = match link_type {
            LinkType::Reference | LinkType::Collapsed | LinkType::Shortcut => {
                definition.and_then(|definition| {
                    borrowed_span(content, &definition.dest, &definition.span).or_else(|| {
                        let label = &content[definition.span.clone()];
                        let head = reference_separator(label)?;
                        let start = definition.span.start + head + 2;
                        match_token(content, start, definition.span.end, &dest_url)
                    })
                })
            }
            LinkType::Inline | LinkType::Autolink => borrowed_span(content, &dest_url, &occurrence)
                .or_else(|| inline_span(content, &occurrence, &dest_url)),
            _ => None,
        };
        links.push(Destination {
            target: dest_url.into_string(),
            occurrence,
            destination: raw,
            definition: definition.map(|definition| definition.span.clone()),
        });
    }
    links
}

fn borrowed_span(source: &str, value: &str, within: &Range<usize>) -> Option<Range<usize>> {
    if value.is_empty() {
        return None;
    }
    let start = (value.as_ptr() as usize).checked_sub(source.as_ptr() as usize)?;
    let end = start.checked_add(value.len())?;
    (within.start <= start && end <= within.end && source.get(start..end) == Some(value))
        .then_some(start..end)
}

fn inline_span(source: &str, occurrence: &Range<usize>, target: &str) -> Option<Range<usize>> {
    let text = source.get(occurrence.clone())?;
    let end = occurrence.end.checked_sub(1)?;
    let mut matches = text.match_indices("](").filter_map(|(offset, _)| {
        let start = occurrence.start + offset + 2;
        let probe = format!("[link]({}", &source[start..occurrence.end]);
        let valid = Parser::new(&probe).into_offset_iter().any(|(event, span)| {
            matches!(event, Event::Start(Tag::Link { dest_url, .. })
                if dest_url.as_ref() == target && span == (0..probe.len()))
        });
        if !valid {
            return None;
        }
        match_token(source, start, end, target)
    });
    let found = matches.next()?;
    matches.next().is_none().then_some(found)
}

fn reference_separator(text: &str) -> Option<usize> {
    let mut escaped = false;
    for (offset, ch) in text.char_indices() {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            ']' if text.as_bytes().get(offset + 1) == Some(&b':') => return Some(offset),
            _ => {}
        }
    }
    None
}

fn match_token(source: &str, start: usize, end: usize, target: &str) -> Option<Range<usize>> {
    let tail = source.get(start..end)?;
    let trimmed = tail.trim_start();
    let start = start + tail.len() - trimmed.len();
    let angle = trimmed.starts_with('<');
    let mut escaped = false;
    let mut depth = 0usize;
    let mut stop = trimmed.len();
    for (offset, ch) in trimmed.char_indices().skip(usize::from(angle)) {
        if escaped {
            escaped = false;
            continue;
        }
        match ch {
            '\\' => escaped = true,
            '>' if angle => {
                stop = offset + 1;
                break;
            }
            '(' if !angle => depth += 1,
            ')' if !angle && depth == 0 => {
                stop = offset;
                break;
            }
            ')' if !angle => depth -= 1,
            ch if !angle && depth == 0 && ch.is_ascii_whitespace() => {
                stop = offset;
                break;
            }
            _ => {}
        }
    }
    let token = trimmed.get(..stop)?;
    if token.is_empty() {
        return None;
    }
    let probe = format!("[link]({token})");
    let parsed = Parser::new(&probe).find_map(|event| match event {
        Event::Start(Tag::Link { dest_url, .. }) => Some(dest_url),
        _ => None,
    })?;
    if &*parsed != target {
        return None;
    }
    if angle {
        token.strip_suffix('>')?;
        return Some(start + 1..start + stop - 1);
    }
    Some(start..start + stop)
}

#[cfg(test)]
mod tests {
    use super::destinations;

    #[test]
    fn locates_inline_and_shared_reference_destinations() {
        let source = "[one](old.md \"old.md\") and [two][shared] and ![three][shared].\n\n`[code](old.md)`\n\n[shared]: <old.md#section> \"caption\"\n";
        let links = destinations(source);
        assert_eq!(links.len(), 3);
        let raw = |index: usize| &source[links[index].destination.clone().unwrap()];
        assert_eq!(raw(0), "old.md");
        assert_eq!(raw(1), "old.md#section");
        assert_eq!(links[1].destination, links[2].destination);
        assert_ne!(links[1].occurrence, links[2].occurrence);
    }

    #[test]
    fn locates_destinations_normalized_by_the_parser() {
        let source = "[inline](old\\(path\\).md) [reference][name]\n\n[name]: <old&amp;new.md>\n";
        let links = destinations(source);
        assert_eq!(links[0].target, "old(path).md");
        assert_eq!(links[1].target, "old&new.md");
        assert_eq!(
            &source[links[0].destination.clone().unwrap()],
            "old\\(path\\).md"
        );
        assert_eq!(
            &source[links[1].destination.clone().unwrap()],
            "old&amp;new.md"
        );
    }
}
