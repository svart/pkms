use super::assets::{self, ContentType};
use super::inline::{escape_html, percent_encode};
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::fs;
use std::path::Path;

pub use pkms_db::project::{
    Diagnostic, Document, Format, LinkedDocument, LinkedTarget, LocalLinkCandidate, Project,
    ProjectCheck, ProjectDocument, ProjectHeading, ProjectLink, ProjectPdfLocation,
    ProjectSearchHit, RelationKind, inventory, inventory_scoped, local_link_candidate,
};

use pkms_db::project::Link;

pub(crate) fn href(id: &str) -> String {
    format!("/?file={}", percent_encode(id))
}

pub(crate) fn line_href(id: &str, line: Option<usize>) -> String {
    let base = href(id);
    line.map_or_else(|| base.clone(), |line| format!("{base}#h-{line}"))
}

pub(super) fn asset(
    project: &Project,
    document: &Document,
    target: &str,
) -> Option<(ContentType, Vec<u8>)> {
    let Link::Asset { path, .. } = document.resolved_link(target)? else {
        return None;
    };
    let path = project.safe_asset_path(document, path)?;
    let mime = project_mime(&path);
    Some((mime, fs::read(path).ok()?))
}

pub(super) fn context_panel(project: &Project, document: &Document) -> String {
    let typed_backlinks: BTreeSet<_> = project
        .relations
        .iter()
        .filter(|relation| relation.target == document.id && relation.kind != RelationKind::Link)
        .map(|relation| &relation.source)
        .collect();
    let mut html = String::new();
    let mut seen = BTreeSet::new();
    for incoming in [true, false] {
        let heading = if incoming {
            "Backlinks"
        } else {
            "Citations and bibliography"
        };
        let class = if incoming {
            "backlinks-panel"
        } else {
            "project-relations"
        };
        let mut rows = String::new();
        for relation in &project.relations {
            let neighbor = if incoming && relation.target == document.id {
                &relation.source
            } else if !incoming
                && relation.source == document.id
                && relation.kind != RelationKind::Link
            {
                &relation.target
            } else {
                continue;
            };
            if relation.kind == RelationKind::Link
                && (typed_backlinks.contains(neighbor) || !seen.insert(neighbor))
            {
                continue;
            }
            let title = &project.documents[neighbor].title;
            let _ = write!(
                rows,
                "<li><a href=\"{}\">{}</a>",
                escape_html(&href(neighbor)),
                escape_html(title),
            );
            if relation.kind != RelationKind::Link {
                let _ = write!(rows, " <small>{}</small>", relation.kind.label());
            }
            if let Some(evidence) = &relation.evidence {
                let location = escape_html(&format!("{}:{}", evidence.path, evidence.line));
                let _ = write!(rows, "<br><small>");
                if let Some(source) = project.document(&evidence.path)
                    && let Some(line) = source.location_line(evidence.line)
                {
                    let _ = write!(
                        rows,
                        "<a href=\"{}\">{location}</a>",
                        escape_html(&line_href(&source.id, Some(line)))
                    );
                } else {
                    rows.push_str(&location);
                }
                let _ = write!(rows, " · {}</small>", escape_html(&evidence.text));
            }
            rows.push_str("</li>\n");
        }
        if incoming || !rows.is_empty() {
            let _ = write!(
                html,
                "<details class=\"side-panel {class}\"><summary>{heading}</summary>"
            );
            if rows.is_empty() {
                html.push_str("<p class=\"panel-empty\">No backlinks</p>");
            } else {
                let _ = write!(html, "<ul>{rows}</ul>");
            }
            html.push_str("</details>");
        }
    }
    format!("<div class=\"project-panels\">{html}</div>")
}
pub(super) fn link_href(document: &Document, target: &str) -> Option<(String, bool)> {
    match document.resolved_link(target)? {
        Link::Document { id, line } => Some((line_href(id, *line), false)),
        Link::Asset { path, fragment } => {
            let mut href = format!(
                "/project-asset?file={}&target={}",
                percent_encode(&document.id),
                percent_encode(target)
            );
            if let Some(fragment) = fragment {
                let _ = write!(href, "#{fragment}");
            }
            Some((href, assets::is_image_path(path)))
        }
    }
}

fn project_mime(path: &Path) -> ContentType {
    match assets::mime_type(path) {
        ContentType::Html | ContentType::Css => ContentType::OctetStream,
        mime => mime,
    }
}
