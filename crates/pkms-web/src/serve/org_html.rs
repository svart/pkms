use super::inline::{escape_html, render_display_math, render_inline, render_standalone_image};
use super::page::{heading_anchor, render_heading_dates, render_heading_tags};
use super::project::Document;
use crate::WebConfig;
use pkms_org::graph::{Graph, Node};
use pkms_org::parser::{DEADLINE_RE, HEADING_RE, Heading, SCHEDULED_RE, parse_note};
use std::collections::BTreeMap;
use std::fmt::Write as FmtWrite;

#[path = "org_html/blocks.rs"]
mod blocks;
#[path = "org_html/lists.rs"]
mod lists;
#[path = "org_html/results.rs"]
mod results;

use blocks::{read_org_block, read_table_el, render_org_block, render_table, render_table_el};
use lists::{
    ListFrame, append_list_continuation as append_list_continuation_html, close_lists, list_item,
    render_list_item as render_list_item_html,
};
use results::{render_org_result, result_after};

pub(super) fn render_org_body(
    graph: &Graph,
    config: &WebConfig,
    node: &Node,
    content: &str,
) -> String {
    OrgBodyRenderer::new(graph, config, node, content).render()
}

pub(super) fn render_project_org_body(
    graph: &Graph,
    config: &WebConfig,
    node: &Node,
    document: &Document,
    content: &str,
    requested_line: Option<usize>,
) -> String {
    let mut renderer = OrgBodyRenderer::new(graph, config, node, content);
    renderer.context.document = Some(document);
    if content == document.content {
        renderer.source_anchors = Some(&document.source_anchors);
        renderer.requested_line = requested_line.filter(|line| {
            !document.source_anchors.contains(line) && !renderer.headings_by_line.contains_key(line)
        });
    }
    renderer.render()
}

struct OrgBodyRenderer<'a> {
    context: OrgRenderContext<'a>,
    lines: Vec<&'a str>,
    headings_by_line: BTreeMap<usize, Heading>,
    html: String,
    paragraph: Vec<&'a str>,
    list_stack: Vec<ListFrame>,
    pending_caption: Option<String>,
    source_anchors: Option<&'a std::collections::BTreeSet<usize>>,
    requested_line: Option<usize>,
}

impl<'a> OrgBodyRenderer<'a> {
    fn new(graph: &'a Graph, config: &'a WebConfig, node: &'a Node, content: &'a str) -> Self {
        let parsed = parse_note(content);
        let headings_by_line = parsed
            .headings
            .into_iter()
            .map(|heading| (heading.line_number, heading))
            .collect();
        Self {
            context: OrgRenderContext {
                graph,
                config,
                node,
                attachment_owner_uuid: node.uuid.to_string(),
                document: None,
            },
            lines: content.lines().collect(),
            headings_by_line,
            html: String::new(),
            paragraph: Vec::new(),
            list_stack: Vec::new(),
            pending_caption: None,
            source_anchors: None,
            requested_line: None,
        }
    }

    fn render(mut self) -> String {
        let mut i = 0;
        while i < self.lines.len() {
            let start = self.html.len();
            let next = self.render_line(i);
            if let Some(anchors) = self.source_anchors {
                let mut markers = String::new();
                let range = i + 1..=next;
                let requested = self.requested_line.filter(|line| range.contains(line));
                for line in anchors.range(range).copied().chain(requested) {
                    let _ = write!(
                        markers,
                        "<span id=\"h-{line}\" class=\"project-line-anchor\"></span>"
                    );
                }
                self.html.insert_str(start, &markers);
            }
            i = next;
        }
        self.end_flow();
        self.html
    }

    fn render_line(&mut self, i: usize) -> usize {
        let line = self.lines[i];
        let trimmed = line.trim();
        let lower = trimmed.to_ascii_lowercase();

        if trimmed == ":PROPERTIES:" {
            return self.skip_properties(i);
        }
        if trimmed.is_empty() {
            self.end_flow_and_drop_caption();
            return i + 1;
        }
        if lower.starts_with("#+title:") || lower.starts_with("#+filetags:") {
            return i + 1;
        }
        if is_planning_line(trimmed) {
            self.end_flow_and_drop_caption();
            return i + 1;
        }
        if lower.starts_with("#+caption:") {
            return self.read_caption(i);
        }
        if let Some((result, next_i)) = render_org_result(&self.context, &self.lines, i) {
            self.end_flow_and_drop_caption();
            self.html.push_str(&result);
            return next_i;
        }
        if let Some(next_i) = self.render_block(i) {
            return next_i;
        }
        if trimmed == r"\[" {
            return self.render_display_math(i);
        }
        if trimmed.starts_with("+-")
            && let Some((rows, next_i)) = read_table_el(&self.lines, i)
        {
            self.end_flow_and_drop_caption();
            self.html.push_str(&render_table_el(&rows, &self.context));
            return next_i;
        }
        if trimmed.starts_with('|') {
            return self.render_table(i);
        }
        if self.render_standalone_image(trimmed) {
            return i + 1;
        }
        if self.render_list_item(line) {
            return i + 1;
        }
        if self.append_list_continuation(line) {
            return i + 1;
        }
        if let Some(cap) = HEADING_RE.captures(line) {
            self.render_heading(i + 1, &cap);
            return i + 1;
        }
        if trimmed.starts_with("#+") {
            self.pending_caption = None;
            return i + 1;
        }

        self.push_paragraph_line(line);
        i + 1
    }

    fn skip_properties(&mut self, start: usize) -> usize {
        self.end_flow();
        let mut i = start + 1;
        while i < self.lines.len() {
            if self.lines[i].trim() == ":END:" {
                return i + 1;
            }
            i += 1;
        }
        i
    }

    fn read_caption(&mut self, i: usize) -> usize {
        self.end_flow();
        let (caption, next_i) = read_caption(&self.lines, i);
        self.pending_caption = caption;
        next_i
    }

    fn render_block(&mut self, i: usize) -> Option<usize> {
        let (block, next_i) = read_org_block(&self.lines, i)?;
        self.end_flow();
        let caption = self.pending_caption.take();
        let block_html = render_org_block(&self.context, &block, caption.as_deref());
        if block.is_src()
            && let Some(result_i) = result_after(&self.lines, next_i)
            && let Some((result_html, result_next_i)) =
                render_org_result(&self.context, &self.lines, result_i)
        {
            self.html.push_str("<div class=\"org-execution\">\n");
            self.html.push_str(&block_html);
            self.html.push_str(&result_html);
            self.html.push_str("</div>\n");
            return Some(result_next_i);
        }
        self.html.push_str(&block_html);
        Some(next_i)
    }

    fn render_display_math(&mut self, i: usize) -> usize {
        self.end_flow_and_drop_caption();
        let (formula, next_i) = read_display_math(&self.lines, i);
        self.html.push_str(&render_display_math(formula.trim()));
        next_i
    }

    fn render_table(&mut self, i: usize) -> usize {
        self.end_flow_and_drop_caption();
        let (table_lines, next_i) = read_table_lines(&self.lines, i);
        self.html
            .push_str(&render_table(&table_lines, &self.context));
        next_i
    }

    fn render_standalone_image(&mut self, trimmed: &str) -> bool {
        if self.context.document.is_some() {
            return false;
        }
        let Some(caption) = self.pending_caption.take() else {
            return false;
        };
        let Some(figure) = render_standalone_image(
            self.context.config,
            self.context.node,
            &self.context.attachment_owner_uuid,
            trimmed,
            &caption,
        ) else {
            return false;
        };
        self.html.push_str(&figure);
        true
    }

    fn render_list_item(&mut self, line: &'a str) -> bool {
        let Some(item) = list_item(line) else {
            return false;
        };
        self.flush_paragraph();
        self.pending_caption = None;
        render_list_item_html(&mut self.html, &mut self.list_stack, item, &self.context);
        true
    }

    fn append_list_continuation(&mut self, line: &str) -> bool {
        if !append_list_continuation_html(&mut self.html, &self.list_stack, line, &self.context) {
            return false;
        }
        self.pending_caption = None;
        true
    }

    fn render_heading(&mut self, line_number: usize, cap: &regex::Captures<'_>) {
        self.end_flow_and_drop_caption();
        self.context.attachment_owner_uuid = self
            .headings_by_line
            .get(&line_number)
            .and_then(|heading| heading.uuid.as_ref().map(ToString::to_string))
            .unwrap_or_else(|| self.context.node.uuid.to_string());
        self.html.push_str(&render_heading_line(
            &self.context,
            &self.headings_by_line,
            line_number,
            cap,
        ));
    }

    fn push_paragraph_line(&mut self, line: &'a str) {
        self.pending_caption = None;
        close_lists(&mut self.html, &mut self.list_stack);
        self.paragraph.push(line);
    }

    fn end_flow_and_drop_caption(&mut self) {
        self.end_flow();
        self.pending_caption = None;
    }

    fn end_flow(&mut self) {
        self.flush_paragraph();
        close_lists(&mut self.html, &mut self.list_stack);
    }

    fn flush_paragraph(&mut self) {
        if self.paragraph.is_empty() {
            return;
        }
        let text = self.paragraph.join("\n");
        self.html.push_str("<p>");
        self.html.push_str(&self.context.render_inline(&text));
        self.html.push_str("</p>\n");
        self.paragraph.clear();
    }
}

pub(super) struct OrgRenderContext<'a> {
    graph: &'a Graph,
    config: &'a WebConfig,
    node: &'a Node,
    attachment_owner_uuid: String,
    document: Option<&'a Document>,
}

impl OrgRenderContext<'_> {
    pub(super) fn render_inline(&self, text: &str) -> String {
        render_inline(
            self.graph,
            self.config,
            self.node,
            &self.attachment_owner_uuid,
            text,
            self.document,
        )
    }
}

fn is_planning_line(trimmed: &str) -> bool {
    SCHEDULED_RE.is_match(trimmed) || DEADLINE_RE.is_match(trimmed)
}

fn read_caption(lines: &[&str], start: usize) -> (Option<String>, usize) {
    let mut caption = lines[start]
        .trim()
        .split_once(':')
        .map(|(_, value)| value.trim().to_string())
        .unwrap_or_default();
    let mut i = start + 1;
    while i < lines.len() {
        let continuation = lines[i].trim();
        if continuation.starts_with("#+") || !continuation.starts_with('#') {
            break;
        }
        if !caption.is_empty() {
            caption.push(' ');
        }
        caption.push_str(continuation.trim_start_matches('#').trim());
        i += 1;
    }
    ((!caption.is_empty()).then_some(caption), i)
}

fn read_display_math(lines: &[&str], start: usize) -> (String, usize) {
    let mut formula = String::new();
    let mut i = start + 1;
    while i < lines.len() && lines[i].trim() != r"\]" {
        formula.push_str(lines[i].trim());
        formula.push('\n');
        i += 1;
    }
    if i < lines.len() {
        i += 1;
    }
    (formula, i)
}

fn read_table_lines<'a>(lines: &[&'a str], start: usize) -> (Vec<&'a str>, usize) {
    let mut table_lines = Vec::new();
    let mut i = start;
    while i < lines.len() && lines[i].trim().starts_with('|') {
        table_lines.push(lines[i].trim());
        i += 1;
    }
    (table_lines, i)
}

fn render_heading_line(
    context: &OrgRenderContext<'_>,
    headings_by_line: &BTreeMap<usize, Heading>,
    line_number: usize,
    cap: &regex::Captures<'_>,
) -> String {
    let level = cap[1].len().saturating_add(1).min(6);
    let raw_todo = cap.get(2).map(|m| m.as_str());
    let todo = raw_todo
        .filter(|state| is_configured_todo_state(context.config, state))
        .unwrap_or_default();
    let title = heading_title_with_visible_prefixes(
        raw_todo.filter(|_| todo.is_empty()),
        cap.get(3).map(|m| m.as_str()),
        cap.get(4).map_or("", |m| m.as_str()),
    );
    let heading = headings_by_line.get(&line_number);
    let anchor = heading_anchor(line_number);
    let mut html = if is_closed_todo_state(context.config, todo) {
        format!(
            "<h{level} id=\"{}\" class=\"closed-heading\">",
            escape_html(&anchor)
        )
    } else {
        format!("<h{level} id=\"{}\">", escape_html(&anchor))
    };
    if !todo.is_empty() {
        html.push_str(&format!(
            "<span class=\"todo\">{}</span> ",
            escape_html(todo)
        ));
    }
    html.push_str(&context.render_inline(&title));
    if let Some(heading) = heading {
        html.push_str(&render_heading_tags(&heading.tags));
    }
    html.push_str(&format!("</h{level}>\n"));
    if let Some(heading) = heading {
        if let Some(uuid) = &heading.uuid {
            html.push_str(&format!(
                "<p class=\"uuid heading-uuid\">{}</p>\n",
                escape_html(uuid)
            ));
        }
        html.push_str(&render_heading_dates(heading));
    }
    html
}

fn is_closed_todo_state(config: &WebConfig, state: &str) -> bool {
    !state.is_empty()
        && config
            .closed_todo_states()
            .iter()
            .any(|closed| closed.eq_ignore_ascii_case(state))
}

pub(super) fn is_configured_todo_state(config: &WebConfig, state: &str) -> bool {
    !state.is_empty()
        && (config
            .open_todo_states()
            .iter()
            .any(|open| open.eq_ignore_ascii_case(state))
            || is_closed_todo_state(config, state))
}

pub(super) fn heading_title_with_visible_prefixes(
    unconfigured_todo: Option<&str>,
    priority: Option<&str>,
    title: &str,
) -> String {
    let mut restored = unconfigured_todo.unwrap_or_default().to_string();
    if let Some(priority) = priority {
        if !restored.is_empty() {
            restored.push(' ');
        }
        let _ = write!(restored, "[#{priority}]");
    }
    if !title.is_empty() {
        if !restored.is_empty() {
            restored.push(' ');
        }
        restored.push_str(title);
    }
    restored
}
