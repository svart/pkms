use super::{
    analytics,
    catalog::{self, Catalog, Destination},
    links,
};
use crate::{
    cli::{CheckArgs, TargetArgs},
    config::workspace::Workspace,
    environment::RuntimeInputs,
    output::OutputContext,
};
use anyhow::{Result, ensure};

mod remote;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
    process::ExitCode,
};

#[derive(Serialize)]
struct Issue<'a> {
    #[serde(flatten)]
    location: Destination<'a>,
    kind: &'static str,
    target: String,
    message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    suggestion: Option<String>,
    #[serde(flatten, skip_serializing_if = "Option::is_none")]
    remote: Option<RemoteFailure>,
}

#[derive(Serialize)]
struct RemoteFailure {
    backend: &'static str,
    error_kind: &'static str,
}

struct Selection {
    files: bool,
    attachments: bool,
    ids: bool,
    filetags: bool,
    self_links: bool,
    overlinks: bool,
    force_overlinks: bool,
}

impl Selection {
    fn all() -> Self {
        Self {
            files: true,
            attachments: true,
            ids: true,
            filetags: true,
            self_links: true,
            overlinks: true,
            force_overlinks: false,
        }
    }
}

#[derive(Default, Serialize)]
struct PdfCoverage<'a> {
    pages_checked: usize,
    unchecked: BTreeSet<&'a Path>,
}

fn collect_issues<'a>(
    catalog: &'a Catalog<'a>,
    edges: &'a [links::Edge<'a>],
    selection: &Selection,
    in_scope: &impl Fn(&Destination<'_>) -> bool,
) -> (Vec<Issue<'a>>, PdfCoverage<'a>) {
    let mut issues = Vec::new();
    let mut counts = BTreeMap::new();
    let allow_overlinks: BTreeSet<_> = catalog
        .documents
        .iter()
        .filter(|doc| doc.source.allow_overlinks)
        .map(|doc| doc.source.name.as_str())
        .collect();
    let pdf_checker = pkms_org::link_check::LocalFileLinkChecker::default();
    let mut pdf = PdfCoverage::default();
    for edge in edges.iter().filter(|edge| in_scope(&edge.source)) {
        let target = &edge.declared_target;
        let (kind, selected) = if target.starts_with("id:") {
            ("id_link", selection.ids)
        } else if target.starts_with("attachment:") {
            ("attachment_link", selection.attachments)
        } else {
            ("file_link", selection.files)
        };
        let report = |kind, message: &str| Issue {
            location: edge.source.clone(),
            kind,
            target: target.clone(),
            message: message.to_owned(),
            suggestion: None,
            remote: None,
        };
        if selected && let Some(message) = edge.issue {
            issues.push(report(kind, message));
        }
        if selected
            && let Some(asset) = &edge.asset
            && asset
                .path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
        {
            let page = asset
                .fragment
                .as_deref()
                .and_then(|value| value.strip_prefix("page="))
                .and_then(pkms_org::link_check::pdf_page_number);
            if let Some(page) = page {
                if let Some(pages) = pdf_checker.pdf_page_count(&asset.path) {
                    pdf.pages_checked += 1;
                    if page > pages {
                        issues.push(report(kind, "PDF page is outside the document"));
                    }
                } else {
                    pdf.unchecked.insert(&asset.path);
                }
            } else if target.contains("#page=") || target.contains("::") {
                issues.push(report(kind, "invalid PDF page"));
            }
        }
        if edge.kind == "link"
            && let Some(destination) = &edge.target
        {
            if selection.self_links
                && edge.source.path == destination.path
                && let Some(doc) = catalog.documents.iter().find(|doc| {
                    doc.path == edge.source.path && doc.source.name == edge.source.source
                })
            {
                let origin = doc
                    .owning_id_heading(edge.source.line)
                    .map_or(1, |heading| heading.line_number);
                let is_id = target.starts_with("id:");
                let self_link = if is_id {
                    origin == destination.line
                } else {
                    destination.line == 1 && !target.contains('#') && !target.contains("::")
                };
                if self_link {
                    let mut issue =
                        report("self_link", "link points to its own document or heading");
                    if !is_id
                        && doc
                            .org
                            .headings
                            .iter()
                            .any(|heading| heading.uuid.is_some())
                    {
                        issue.suggestion =
                            doc.org.uuids.first().map(|id| {
                                format!("Use id:{id} to refer to the document explicitly")
                            });
                    }
                    issues.push(issue);
                }
            }
            if selection.overlinks
                && (selection.force_overlinks || !allow_overlinks.contains(edge.source.source))
            {
                let key = (
                    edge.source.path,
                    destination.path,
                    destination.line,
                    destination.included_anchor.as_deref(),
                );
                let count = counts.entry(key).or_insert(0);
                *count += 1;
                if *count == 2 {
                    issues.push(report(
                        "overlink",
                        "more than one link points to this destination",
                    ));
                }
            }
        }
    }

    let mut namespaces = BTreeMap::new();
    let mut files = BTreeSet::new();
    for doc in &catalog.documents {
        if !files.insert((&doc.source.root, &doc.path)) {
            continue;
        }
        if selection.ids {
            for (id, line) in doc.id_entries() {
                namespaces
                    .entry((&doc.source.root, id))
                    .or_insert_with(Vec::new)
                    .push(doc.destination(line, None));
            }
        }
        if selection.filetags && links::is_org(doc) {
            for (tags, message) in pkms_org::parser::validate_filetags_format(&doc.text) {
                issues.push(Issue {
                    location: doc.destination(1, None),
                    kind: "filetags",
                    target: tags,
                    message,
                    suggestion: None,
                    remote: None,
                });
            }
        }
    }
    for ((_, id), locations) in namespaces
        .into_iter()
        .filter(|(_, locations)| locations.len() > 1)
    {
        issues.extend(locations.into_iter().map(|location| Issue {
            location,
            kind: "duplicate_id",
            target: id.to_owned(),
            message: "Org ID has more than one declaration in the owning source".to_owned(),
            suggestion: None,
            remote: None,
        }));
    }
    issues.retain(|issue| in_scope(&issue.location));
    issues.sort_by(|a, b| {
        (&a.location.reference, a.location.line, a.kind, &a.target).cmp(&(
            &b.location.reference,
            b.location.line,
            b.kind,
            &b.target,
        ))
    });
    (issues, pdf)
}

pub(super) fn check(
    workspace: &Workspace,
    args: &CheckArgs,
    runtime: &RuntimeInputs,
    output: &OutputContext,
) -> Result<ExitCode> {
    ensure!(
        !args.remote_file_links || cfg!(feature = "ssh"),
        "SSH file-link checks are not available in this build. Rebuild with --features ssh."
    );
    let catalog = catalog::load(workspace)?;
    let edges = links::collect(&catalog, runtime.home_dir.as_deref());
    let explicit = args.remote_file_links
        || args.stats
        || args.file_links
        || args.id_links
        || args.attachment_links
        || args.filetags
        || args.self_links
        || args.overlinks
        || args.cross_links.is_some();
    let selection = if explicit {
        Selection {
            files: args.file_links,
            attachments: args.attachment_links,
            ids: args.id_links,
            filetags: args.filetags,
            self_links: args.self_links,
            overlinks: args.overlinks,
            force_overlinks: args.overlinks,
        }
    } else {
        Selection::all()
    };
    let matches_path = |source: &str, path: &Path| {
        args.path_prefix.as_deref().is_none_or(|prefix| {
            let path = if prefix.is_absolute() {
                path
            } else {
                workspace
                    .sources
                    .iter()
                    .find(|entry| entry.name == source)
                    .and_then(|entry| path.strip_prefix(&entry.root).ok())
                    .unwrap_or(path)
            };
            path.starts_with(prefix.strip_prefix(".").unwrap_or(prefix))
        })
    };
    let in_scope = |location: &Destination<'_>| matches_path(location.source, location.path);
    let (mut issues, pdf) = collect_issues(&catalog, &edges, &selection, &in_scope);
    if args.remote_file_links {
        issues.extend(remote::check(&catalog, &workspace.home, runtime, &in_scope));
    }
    let mut inventory_issues = Vec::new();
    if selection.files {
        for (&source, project) in &catalog.projects {
            for issue in &project.diagnostics {
                if issue.line.is_none() && matches_path(source, &project.root().join(&issue.source))
                {
                    inventory_issues.push((source, issue));
                }
            }
        }
    }
    let cross_links = if let Some(pair) = &args.cross_links {
        let a = catalog::resolve(workspace, &catalog, &pair[0])?.document;
        let b = catalog::resolve(workspace, &catalog, &pair[1])?.document;
        let count = |from: &Path, to: &Path| {
            edges
                .iter()
                .filter(|edge| {
                    edge.source.path == from
                        && edge.target.as_ref().is_some_and(|target| target.path == to)
                })
                .count()
        };
        Some(serde_json::json!({
            "source": a.destination(1, None), "target": b.destination(1, None),
            "source_to_target": count(&a.path, &b.path), "target_to_source": count(&b.path, &a.path)
        }))
    } else {
        None
    };
    let stats = (!explicit || args.stats).then(|| analytics::summary(&catalog, &edges));
    let healthy = issues.is_empty() && inventory_issues.is_empty();
    if output.is_structured() {
        output.print_structured(&serde_json::json!({
            "workspace": workspace.name, "healthy": healthy, "issues": issues, "stats": stats,
            "cross_links": cross_links, "pdf": pdf,
            "inventory_issues": inventory_issues.iter().map(|(source, issue)| serde_json::json!({
                "source": source, "path": issue.source, "target": issue.target, "message": issue.reason
            })).collect::<Vec<_>>(),
        }))?;
    } else {
        if let Some(stats) = stats {
            println!(
                "{} documents, {} links in {}",
                stats.total_notes, stats.total_links, workspace.name
            );
        }
        if let Some(pair) = cross_links {
            println!(
                "{} → {}: {}, reverse: {}",
                pair["source"]["ref"],
                pair["target"]["ref"],
                pair["source_to_target"],
                pair["target_to_source"]
            );
        }
        for issue in &issues {
            print_issue(issue);
        }
        for (source, issue) in &inventory_issues {
            println!(
                "{source}:{} → {} ({})",
                issue.source, issue.target, issue.reason
            );
        }
        for path in &pdf.unchecked {
            println!("Unchecked PDF page count: {}", path.display());
        }
        println!(
            "{} issue(s) in {}",
            issues.len() + inventory_issues.len(),
            workspace.name
        );
    }
    Ok(if healthy {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

#[derive(Serialize)]
struct Validation<'a> {
    #[serde(flatten)]
    location: Destination<'a>,
    healthy: bool,
    issues: Vec<&'a Issue<'a>>,
    outgoing: usize,
    incoming: usize,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    heading_uuids: Vec<&'a str>,
}

pub(super) fn validate(
    workspace: &Workspace,
    args: &TargetArgs,
    home: Option<&Path>,
    output: &OutputContext,
) -> Result<()> {
    let targets = super::read_targets(args.target.as_deref(), args.from_stdin)?;
    let catalog = catalog::load(workspace)?;
    let edges = links::collect(&catalog, home);
    let (issues, _) = collect_issues(&catalog, &edges, &Selection::all(), &|_| true);
    let reports = targets
        .iter()
        .map(|(target, _)| {
            let selection = catalog::resolve(workspace, &catalog, target)?;
            let doc = selection.document;
            let issues: Vec<_> = issues
                .iter()
                .filter(|issue| issue.location.path == doc.path)
                .collect();
            Ok(Validation {
                location: selection.destination(selection.line),
                healthy: issues.is_empty(),
                issues,
                heading_uuids: doc
                    .org
                    .headings
                    .iter()
                    .filter_map(|heading| heading.uuid.as_deref())
                    .collect(),
                outgoing: edges
                    .iter()
                    .filter(|edge| edge.source.path == doc.path)
                    .count(),
                incoming: edges
                    .iter()
                    .filter(|edge| {
                        edge.target
                            .as_ref()
                            .is_some_and(|target| target.path == doc.path)
                    })
                    .count(),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    if output.is_ndjson() {
        output.print_ndjson(&reports)
    } else if output.is_structured() {
        output.print_json_adaptive(&reports)
    } else {
        for report in reports {
            println!(
                "{} ({}): {}",
                report.location.title,
                report.location.reference,
                if report.healthy {
                    "healthy".to_owned()
                } else {
                    format!("{} issue(s)", report.issues.len())
                }
            );
            for issue in report.issues {
                print_issue(issue);
            }
        }
        Ok(())
    }
}

fn print_issue(issue: &Issue<'_>) {
    println!(
        "{}:{} ({}) → {} ({})",
        issue.location.reference,
        issue.location.line,
        issue.location.title,
        issue.target,
        issue.message
    );
    if let Some(suggestion) = &issue.suggestion {
        println!("  {suggestion}");
    }
}
