use super::inline::{escape_html, percent_encode, render_formatted_text};
use super::markdown_html::{render_markdown, render_markdown_with_links};
use super::org_html::{
    heading_title_with_visible_prefixes, is_configured_todo_state, render_org_body,
    render_project_org_body,
};
use super::project::{Document, Format, Project};
use super::{page_css, page_js};
use crate::WebConfig;
use pkms_md::MarkdownHeading;
use pkms_org::domain::NoteId;
use pkms_org::graph::{Graph, Node};
use pkms_org::org_edit::parsed_heading_subtree_end_index;
use pkms_org::parser::{HEADING_RE, Heading, parse_note, strip_org_links};
use std::collections::BTreeMap;
use std::fmt::Write as FmtWrite;
use std::path::Path;

const THEME_JS: &str = include_str!("theme.js");
const NOTE_PREVIEW: &str = r#"<aside id="note-preview" class="note-preview" data-preview-url="/preview" aria-live="polite" hidden></aside>"#;
pub(super) const THEME_BUTTON: &str = r#"<button type="button" class="theme-toggle" hidden>
<svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true" focusable="false">
<path class="theme-moon" d="M20.9 13.35A9 9 0 0 1 10.65 3.1 9 9 0 1 0 20.9 13.35Z"/>
<g class="theme-sun">
<circle cx="12" cy="12" r="4"/>
<path d="M12 2v2m0 16v2M2 12h2m16 0h2M4.93 4.93l1.42 1.42m11.3 11.3 1.42 1.42m0-14.14-1.42 1.42m-11.3 11.3-1.42 1.42"/>
</g>
</svg>
</button>"#;

pub(crate) fn render_markdown_html(path: &Path, request_path: &str, content: &str) -> String {
    let rendered = render_markdown(content, request_path);
    let contents = render_markdown_contents_panel(&rendered.headings);
    let fallback_title = path
        .file_stem()
        .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned());
    let title = rendered
        .headings
        .iter()
        .find(|heading| heading.level == 1)
        .map_or(fallback_title.as_str(), |heading| heading.title.as_str());
    let fallback_heading = if rendered.headings.iter().any(|heading| heading.level == 1) {
        String::new()
    } else {
        format!("<h1>{}</h1>\n", escape_html(&fallback_title))
    };
    render_standalone_html(StandalonePage {
        title,
        eyebrow: "pkms markdown",
        request_path,
        contents: &contents,
        additional_panels: "",
        preview: "",
        heading: &fallback_heading,
        body_class: "markdown-body",
        body: &rendered.body,
    })
}

pub(crate) fn render_standalone_org_html(
    graph: &Graph,
    config: &WebConfig,
    path: &Path,
    request_path: &str,
    content: &str,
) -> String {
    let node = standalone_org_node(path, content);
    let title = &node.title;
    let body = render_org_body(graph, config, &node, content);
    let contents = render_contents_panel(config, content);
    let heading = format!("<h1>{}</h1>\n", escape_html(title));
    render_standalone_html(StandalonePage {
        title,
        eyebrow: "pkms org file",
        request_path,
        contents: &contents,
        additional_panels: "",
        preview: "",
        heading: &heading,
        body_class: "org-file-body",
        body: &body,
    })
}

pub(super) fn render_project_html(
    graph: &Graph,
    config: &WebConfig,
    project: &Project,
    document: &Document,
    requested_line: Option<usize>,
) -> String {
    let (body, contents, has_heading, body_class) = match document.format {
        Format::Org => (
            project_org_body(graph, config, document, &document.content, requested_line),
            render_contents_panel(config, &document.content),
            false,
            "org-file-body",
        ),
        Format::Markdown => {
            let rendered = render_markdown_with_links(&document.content, &|target| {
                project_markdown_destination(document, target)
            });
            let contents = render_markdown_contents_panel(&rendered.headings);
            let has_heading = rendered
                .headings
                .iter()
                .find(|heading| heading.level == 1)
                .is_some_and(|heading| heading.title == document.title);
            (rendered.body, contents, has_heading, "markdown-body")
        }
        Format::Text => {
            let mut body = String::from("<pre class=\"project-source\"><code>");
            for (index, line) in document.content.lines().enumerate() {
                let number = index + 1;
                let _ = writeln!(body, "<span id=\"h-{number}\">{}</span>", escape_html(line));
            }
            body.push_str("</code></pre>");
            (body, String::new(), false, "project-text-body")
        }
    };
    let mut heading = if has_heading {
        String::new()
    } else {
        format!("<h1>{}</h1>", escape_html(&document.title))
    };
    if let Some(parsed) = document.org() {
        heading.push_str(&render_tag_list("Note tags", &parsed.filetags, "note-tags"));
        if let Some((id, _)) = document.org_ids().find(|(_, line)| line.is_none()) {
            let _ = write!(heading, "<p class=\"uuid\">{}</p>", escape_html(id));
        }
    }
    render_standalone_html(StandalonePage {
        title: &document.title,
        eyebrow: &document.id,
        request_path: &document.id,
        contents: &contents,
        additional_panels: &super::project::context_panel(project, document),
        preview: NOTE_PREVIEW,
        heading: &heading,
        body_class,
        body: &body,
    })
}

pub(super) fn render_project_context(
    graph: &Graph,
    config: &WebConfig,
    document: &Document,
    line: Option<usize>,
) -> Option<String> {
    let content = if let Some(line) = line {
        let start = line.checked_sub(1)?;
        let end = if document.format == Format::Text {
            line.saturating_add(3)
        } else {
            let section = document
                .sections
                .iter()
                .find(|section| section.line == line)?;
            document
                .sections
                .iter()
                .find(|next| next.line > line && next.level <= section.level)
                .map_or(usize::MAX, |next| next.line - 1)
        };
        std::borrow::Cow::Owned(
            document
                .content
                .lines()
                .skip(start)
                .take(end - start)
                .collect::<Vec<_>>()
                .join("\n"),
        )
    } else {
        std::borrow::Cow::Borrowed(document.content.as_str())
    };
    Some(match document.format {
        Format::Org => project_org_body(graph, config, document, &content, None),
        Format::Markdown => {
            render_markdown_with_links(&content, &|target| {
                project_markdown_destination(document, target)
            })
            .body
        }
        Format::Text => format!("<pre><code>{}</code></pre>", escape_html(&content)),
    })
}

fn project_org_body(
    graph: &Graph,
    config: &WebConfig,
    document: &Document,
    content: &str,
    requested_line: Option<usize>,
) -> String {
    let node = standalone_org_node(&document.path, &document.content);
    render_project_org_body(graph, config, &node, document, content, requested_line)
}

fn project_markdown_destination(document: &Document, target: &str) -> String {
    let target = target.trim();
    if let Some((href, _)) = super::project::link_href(document, target) {
        return href;
    }
    if target.starts_with("//")
        || target.split_once(':').is_some_and(|(scheme, _)| {
            matches!(
                scheme.to_ascii_lowercase().as_str(),
                "http" | "https" | "mailto"
            )
        })
    {
        return target.to_owned();
    }
    "#".into()
}

pub(super) fn standalone_org_node(path: &Path, content: &str) -> Node {
    let parsed = parse_note(content);
    let title = parsed.title.clone().unwrap_or_else(|| {
        path.file_stem()
            .map_or_else(String::new, |stem| stem.to_string_lossy().into_owned())
    });
    let headings_count = parsed.headings.len();
    let heading_uuids = parsed.heading_uuids();
    let has_todos = parsed.has_todo_headings();
    Node {
        uuid: NoteId::new(path.to_string_lossy().into_owned()),
        title,
        path: path.to_path_buf(),
        filetags: parsed.filetags,
        categories: parsed.categories,
        aliases: parsed.aliases,
        refs: parsed.roam_refs,
        outgoing: parsed.outgoing,
        headings_count,
        heading_uuids,
        has_todos,
    }
}

#[derive(Clone, Copy)]
struct StandalonePage<'a> {
    title: &'a str,
    eyebrow: &'a str,
    request_path: &'a str,
    contents: &'a str,
    additional_panels: &'a str,
    preview: &'a str,
    heading: &'a str,
    body_class: &'a str,
    body: &'a str,
}

fn render_standalone_html(page: StandalonePage<'_>) -> String {
    let StandalonePage {
        title,
        eyebrow,
        request_path,
        contents,
        additional_panels,
        preview,
        heading,
        body_class,
        body,
    } = page;
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<link rel="icon" href="/favicon.svg" type="image/svg+xml">
<title>{}</title>
<script>{THEME_JS}</script>
<style>{}</style>
</head>
<body>
<div class="note-panels">
{contents}
{additional_panels}
</div>
{preview}
<main>
<header class="note-header">
<div class="note-header-actions">
<p class="eyebrow">{}</p>
<div class="note-actions">
{THEME_BUTTON}
<button type="button" class="open-note-button" data-open-url="/open?file={}">Open in Emacs</button>
</div>
</div>
{heading}</header>
<article class="note-body {body_class}">
{}
</article>
</main>
<script>{}</script>
</body>
</html>"#,
        escape_html(title),
        page_css(),
        escape_html(eyebrow),
        percent_encode(request_path),
        body,
        page_js()
    )
}

fn render_markdown_contents_panel(headings: &[MarkdownHeading]) -> String {
    let mut html = String::from(
        "<details class=\"side-panel contents-panel\">\n<summary>Contents</summary>\n",
    );
    if headings.is_empty() {
        html.push_str("<p class=\"panel-empty\">No headings</p>\n");
    } else {
        html.push_str("<nav aria-label=\"Note contents\"><ol class=\"outline-list\">\n");
        for heading in headings {
            let indent = heading.level.saturating_sub(1);
            let _ = writeln!(
                html,
                "<li style=\"--outline-depth: {indent}\"><a href=\"#{}\">{}</a></li>",
                heading_anchor(heading.line_number),
                escape_html(&heading.title)
            );
        }
        html.push_str("</ol></nav>\n");
    }
    html.push_str("</details>\n");
    html
}

pub(crate) fn render_note_html(
    graph: &Graph,
    config: &WebConfig,
    node: &Node,
    content: &str,
) -> String {
    let body = render_org_body(graph, config, node, content);
    let contents = render_contents_panel(config, content);
    let backlinks = render_backlinks_panel(graph, node);
    let tags = render_tag_list("Note tags", &node.filetags, "note-tags");
    let title = escape_html(&node.title);
    format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<link rel="icon" href="/favicon.svg" type="image/svg+xml">
<title>{title}</title>
<script>{THEME_JS}</script>
<style>{}</style>
</head>
<body>
<div class="note-panels">
{contents}
{backlinks}
</div>
{NOTE_PREVIEW}
<main>
<header class="note-header">
<div class="note-header-actions">
<p class="eyebrow">pkms note</p>
<div class="note-actions">
{THEME_BUTTON}
<button type="button" class="open-note-button" data-open-url="/open?id={}">Open in Emacs</button>
</div>
</div>
<h1>{title}</h1>
{tags}
<p class="uuid">{}</p>
</header>
<article class="note-body">
{body}
</article>
</main>
<script>{}</script>
</body>
</html>"#,
        page_css(),
        percent_encode(&node.uuid),
        escape_html(&node.uuid),
        page_js()
    )
}

pub(crate) fn render_preview_html(
    graph: &Graph,
    config: &WebConfig,
    node: &Node,
    content: &str,
) -> String {
    let body = if let Some(block) = heading_preview_content(graph, node, content) {
        render_org_body(graph, config, node, &block)
    } else {
        render_org_body(graph, config, node, content)
    };
    let tags = render_tag_list("Note tags", &node.filetags, "note-tags");
    let title = escape_html(&node.title);
    format!(
        "<section class=\"note-preview-content\" data-preview-note=\"{}\">\n<header class=\"note-preview-header\">\n<p class=\"eyebrow\">pkms note</p>\n<h1>{title}</h1>\n{tags}</header>\n<article class=\"note-body note-preview-body\">\n{body}</article>\n</section>\n",
        escape_html(&node.uuid)
    )
}

pub(super) fn render_search_context(
    graph: &Graph,
    config: &WebConfig,
    node: &Node,
    content: &str,
    line: Option<usize>,
) -> Option<String> {
    let section = if let Some(line) = line {
        let headings = parse_note(content).headings;
        let target = headings
            .iter()
            .find(|heading| heading.line_number == line)?;
        Some(heading_subtree_content(&headings, target, content)?)
    } else {
        None
    };
    Some(render_org_body(
        graph,
        config,
        node,
        section.as_deref().unwrap_or(content),
    ))
}

fn heading_preview_content(graph: &Graph, node: &Node, content: &str) -> Option<String> {
    graph.primary_uuid_for_heading(&node.uuid)?;
    let headings = parse_note(content).headings;
    let target = headings
        .iter()
        .find(|heading| heading.uuid.as_deref() == Some(node.uuid.as_str()))?;
    heading_subtree_content(&headings, target, content)
}

fn heading_subtree_content(
    headings: &[Heading],
    target: &Heading,
    content: &str,
) -> Option<String> {
    let start = target.line_number.checked_sub(1)?;
    let lines: Vec<&str> = content.lines().collect();
    let end = parsed_heading_subtree_end_index(headings, target, lines.len());
    Some(lines.get(start..end)?.join("\n"))
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct OutlineHeading {
    level: usize,
    line_number: usize,
    todo: Option<String>,
    title: String,
}

fn collect_outline_headings(config: &WebConfig, content: &str) -> Vec<OutlineHeading> {
    content
        .lines()
        .enumerate()
        .filter_map(|(idx, line)| {
            let cap = HEADING_RE.captures(line)?;
            let raw_todo = cap.get(2).map(|m| m.as_str());
            let todo = raw_todo
                .filter(|state| is_configured_todo_state(config, state))
                .map(std::string::ToString::to_string);
            let title = heading_title_with_visible_prefixes(
                raw_todo.filter(|_| todo.is_none()),
                cap.get(3).map(|m| m.as_str()),
                cap.get(4).map_or("", |m| m.as_str()),
            );
            Some(OutlineHeading {
                level: cap[1].len(),
                line_number: idx + 1,
                todo,
                title,
            })
        })
        .collect()
}

fn render_contents_panel(config: &WebConfig, content: &str) -> String {
    let headings = collect_outline_headings(config, content);
    let mut html = String::from(
        "<details class=\"side-panel contents-panel\">\n<summary>Contents</summary>\n",
    );
    if headings.is_empty() {
        html.push_str("<p class=\"panel-empty\">No headings</p>\n");
    } else {
        html.push_str("<nav aria-label=\"Note contents\"><ol class=\"outline-list\">\n");
        for heading in headings {
            let indent = heading.level.saturating_sub(1);
            let _ = writeln!(
                html,
                "<li style=\"--outline-depth: {indent}\"><a href=\"#{}\">{}</a></li>",
                heading_anchor(heading.line_number),
                render_outline_heading_label(&heading)
            );
        }
        html.push_str("</ol></nav>\n");
    }
    html.push_str("</details>\n");
    html
}

fn render_outline_heading_label(heading: &OutlineHeading) -> String {
    let mut label = String::new();
    if let Some(todo) = heading.todo.as_deref().filter(|todo| !todo.is_empty()) {
        let _ = write!(label, "<span class=\"todo\">{}</span> ", escape_html(todo));
    }
    label.push_str(&render_formatted_text(&strip_org_links(&heading.title)));
    label
}

fn render_tag_list(label: &str, tags: &[String], class_name: &str) -> String {
    if tags.is_empty() {
        return String::new();
    }
    let mut html = format!(
        "<div class=\"tag-list {class_name}\" aria-label=\"{}\">",
        escape_html(label)
    );
    for tag in tags {
        html.push_str(&render_tag(tag));
    }
    html.push_str("</div>\n");
    html
}

pub(super) fn render_heading_tags(tags: &[String]) -> String {
    if tags.is_empty() {
        return String::new();
    }
    let mut html = String::from(" <span class=\"heading-tags\" aria-label=\"Heading tags\">");
    for tag in tags {
        html.push_str(&render_tag(tag));
    }
    html.push_str("</span>");
    html
}

fn render_tag(tag: &str) -> String {
    format!("<span class=\"tag\">#{}</span>", escape_html(tag))
}

pub(super) fn render_heading_dates(heading: &Heading) -> String {
    if heading.scheduled.is_none() && heading.deadline.is_none() {
        return String::new();
    }
    let mut html = String::from("<div class=\"heading-meta\" aria-label=\"Heading planning\">\n");
    if let Some(scheduled) = heading.scheduled.as_deref() {
        html.push_str(&render_planning_item(
            "Scheduled",
            "planning-scheduled",
            scheduled,
        ));
    }
    if let Some(deadline) = heading.deadline.as_deref() {
        html.push_str(&render_planning_item(
            "Deadline",
            "planning-deadline",
            deadline,
        ));
    }
    html.push_str("</div>\n");
    html
}

fn render_planning_item(label: &str, class_name: &str, timestamp: &str) -> String {
    let display = display_timestamp(timestamp);
    let datetime = timestamp_date(timestamp)
        .map(|date| format!(" datetime=\"{}\"", escape_html(date)))
        .unwrap_or_default();
    format!(
        "<span class=\"planning {class_name}\"><span class=\"planning-label\">{}</span> <time{datetime}>{}</time></span>\n",
        escape_html(label),
        escape_html(&display)
    )
}

fn display_timestamp(timestamp: &str) -> String {
    timestamp
        .trim()
        .trim_start_matches('<')
        .trim_end_matches('>')
        .replace(">--<", " - ")
        .to_string()
}

fn timestamp_date(timestamp: &str) -> Option<&str> {
    let inner = timestamp.trim().strip_prefix('<')?;
    let date = inner.get(0..10)?;
    (date.len() == 10
        && date.as_bytes().get(4) == Some(&b'-')
        && date.as_bytes().get(7) == Some(&b'-'))
    .then_some(date)
}

fn render_backlinks_panel(graph: &Graph, node: &Node) -> String {
    let mut incoming: BTreeMap<(String, String), &Node> = BTreeMap::new();
    for uuid in graph.backlinks_to(node.uuid.as_str()) {
        if let Some(source) = graph.node(uuid.as_str()) {
            incoming.insert(
                (source.title.to_ascii_lowercase(), source.uuid.to_string()),
                source,
            );
        }
    }

    let mut html = String::from(
        "<details class=\"side-panel backlinks-panel\">\n<summary>Backlinks</summary>\n",
    );
    if incoming.is_empty() {
        html.push_str("<p class=\"panel-empty\">No backlinks</p>\n");
    } else {
        html.push_str("<nav aria-label=\"Backlinks\"><ol class=\"backlink-list\">\n");
        for source in incoming.values() {
            let _ = writeln!(
                html,
                "<li><a href=\"/?id={}\">{}</a></li>",
                percent_encode(&source.uuid),
                escape_html(&source.title)
            );
        }
        html.push_str("</ol></nav>\n");
    }
    html.push_str("</details>\n");
    html
}

pub(super) fn heading_anchor(line_number: usize) -> String {
    format!("h-{line_number}")
}
