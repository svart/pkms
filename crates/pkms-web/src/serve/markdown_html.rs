use super::highlight::highlight_code;
use super::inline::{escape_html, percent_encode};
use pkms_md::{self as markdown, MarkdownHeading, Mode};
use pulldown_cmark::{CodeBlockKind, CowStr, Event, Tag, TagEnd, html};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct RenderedMarkdown {
    pub(super) body: String,
    pub(super) headings: Vec<MarkdownHeading>,
}

pub(super) fn render_markdown(content: &str, request_path: &str) -> RenderedMarkdown {
    render(content, Mode::Standalone, &|destination| {
        safe_destination(CowStr::from(destination), request_path).into_string()
    })
}

pub(super) fn render_markdown_with_links(
    content: &str,
    destination: &impl Fn(&str) -> String,
) -> RenderedMarkdown {
    render(content, Mode::Project, destination)
}

fn render(content: &str, mode: Mode, destination: &impl Fn(&str) -> String) -> RenderedMarkdown {
    let mut events = Vec::new();
    let mut fenced_language = None;

    let headings = markdown::scan(content, mode, |event, heading_line, _| {
        let event = match event {
            Event::Start(Tag::Heading { level, .. }) => Event::Start(Tag::Heading {
                level,
                id: Some(CowStr::from(format!("h-{heading_line}"))),
                classes: Vec::new(),
                attrs: Vec::new(),
            }),
            Event::Start(Tag::CodeBlock(kind)) => {
                fenced_language = match &kind {
                    CodeBlockKind::Fenced(info) => info
                        .split_whitespace()
                        .next()
                        .filter(|language| !language.is_empty())
                        .map(str::to_string),
                    CodeBlockKind::Indented => None,
                };
                Event::Start(Tag::CodeBlock(kind))
            }
            Event::Start(Tag::Link {
                link_type,
                dest_url,
                title,
                id,
            }) => Event::Start(Tag::Link {
                link_type,
                dest_url: CowStr::from(destination(&dest_url)),
                title,
                id,
            }),
            Event::Start(Tag::Image {
                link_type,
                dest_url,
                title,
                id,
            }) => Event::Start(Tag::Image {
                link_type,
                dest_url: CowStr::from(destination(&dest_url)),
                title,
                id,
            }),
            Event::End(TagEnd::CodeBlock) => {
                fenced_language = None;
                Event::End(TagEnd::CodeBlock)
            }
            Event::Text(text) => {
                if let Some(language) = fenced_language.as_deref() {
                    Event::Html(CowStr::from(highlight_code(language, &text)))
                } else {
                    Event::Text(text)
                }
            }
            Event::Html(raw) | Event::InlineHtml(raw) => Event::Text(raw),
            event => event,
        };
        events.push(event);
    });

    let mut body = String::new();
    let anchors = markdown::anchors(&headings);
    let mut counts = BTreeMap::new();
    for anchor in &anchors {
        *counts.entry(anchor.as_str()).or_insert(0usize) += 1;
    }
    let line_anchors: BTreeSet<_> = headings
        .iter()
        .map(|heading| format!("h-{}", heading.line_number))
        .collect();
    let mut anchors = anchors.iter();
    html::push_html(
        &mut body,
        events.into_iter().flat_map(|event| {
            let alias = if matches!(event, Event::Start(Tag::Heading { .. })) {
                anchors.next().filter(|anchor| {
                    !line_anchors.contains(*anchor) && counts[anchor.as_str()] == 1
                })
            } else {
                None
            };
            let alias = alias.map(|anchor| {
                Event::Html(CowStr::from(format!(
                    "<span id=\"{}\" class=\"project-line-anchor\"></span>",
                    escape_html(anchor)
                )))
            });
            alias.into_iter().chain([event])
        }),
    );
    RenderedMarkdown { body, headings }
}

fn safe_destination<'a>(destination: CowStr<'a>, request_path: &str) -> CowStr<'a> {
    let trimmed = destination.trim();
    if is_document_destination(trimmed) {
        return destination;
    }
    let scheme = trimmed
        .split_once(':')
        .map(|(scheme, _)| scheme.to_ascii_lowercase());
    match scheme.as_deref() {
        None => CowStr::from(format!(
            "/markdown-asset?file={}&target={}",
            percent_encode(request_path),
            percent_encode(trimmed)
        )),
        Some("http" | "https" | "mailto") => destination,
        Some(_) => CowStr::Borrowed("#"),
    }
}

pub(super) fn declares_local_asset(content: &str, target: &str) -> bool {
    is_local_asset_destination(target) && markdown::declares_standalone_target(content, target)
}

fn is_local_asset_destination(destination: &str) -> bool {
    !is_document_destination(destination) && !destination.contains(':')
}

fn is_document_destination(destination: &str) -> bool {
    destination.starts_with('#') || destination.starts_with('?') || destination.starts_with("//")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn renders_anchored_headings_and_escapes_raw_html() {
        let rendered = render_markdown(
            "# Title\n\n## Details\n\n<script>bad()</script>\n\n[bad](javascript:alert(1))\n",
            "/tmp/guide.md",
        );

        assert!(rendered.body.contains("<h1 id=\"h-1\">Title</h1>"));
        assert!(rendered.body.contains("<h2 id=\"h-3\">Details</h2>"));
        assert!(rendered.body.contains("&lt;script&gt;bad()&lt;/script&gt;"));
        assert!(rendered.body.contains("<a href=\"#\">bad</a>"));
        assert!(!rendered.body.contains("javascript:"));
        assert_eq!(
            rendered.headings,
            [
                MarkdownHeading {
                    level: 1,
                    line_number: 1,
                    title: "Title".to_string(),
                    explicit_id: None,
                },
                MarkdownHeading {
                    level: 2,
                    line_number: 3,
                    title: "Details".to_string(),
                    explicit_id: None,
                },
            ]
        );
    }

    #[test]
    fn rewrites_local_assets_and_preserves_document_and_web_destinations() {
        let rendered = render_markdown(
            "![Relative](<images/pic one.png>)\n\n[Absolute](/tmp/report.pdf)\n\n[Section](#part)\n\n[Web](https://example.com)\n",
            "/tmp/guide.md",
        );

        assert!(
            rendered
                .body
                .contains("src=\"/markdown-asset?file=%2Ftmp%2Fguide.md&amp;target=images%2Fpic%20one.png\" alt=\"Relative\""),
            "{}",
            rendered.body
        );
        assert!(rendered.body.contains(
            "href=\"/markdown-asset?file=%2Ftmp%2Fguide.md&amp;target=%2Ftmp%2Freport.pdf\""
        ));
        assert!(rendered.body.contains("href=\"#part\""));
        assert!(rendered.body.contains("href=\"https://example.com\""));
    }

    #[test]
    fn recognizes_only_declared_local_assets() {
        let content = "![Image](pic.png)\n\n[Web](https://example.com)\n";

        assert!(declares_local_asset(content, "pic.png"));
        assert!(!declares_local_asset(content, "missing.png"));
        assert!(!declares_local_asset(content, "https://example.com"));
    }

    #[test]
    fn highlights_fenced_cpp_source_code() {
        let rendered = render_markdown(
            "```c++\n#include <vector>\nclass ThisIsClass {\npublic:\n    int value;\n};\n```\n",
            "/tmp/guide.md",
        );

        assert!(rendered.body.contains("<code class=\"language-c++\">"));
        assert!(rendered.body.contains("<span class=\"syn-"));
        assert!(rendered.body.contains("ThisIsClass"));
        assert!(rendered.body.contains("&lt;"));
        assert!(rendered.body.contains("&gt;"));
        assert!(!rendered.body.contains("<vector>"));
    }
}
