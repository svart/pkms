use super::{
    catalog::{self, Catalog, Destination, Document},
    links,
};
use crate::{
    cli::{OrphansArgs, StatsArgs, SuggestArgs},
    commands::scope,
    config::workspace::Workspace,
    output::OutputContext,
};
use anyhow::Result;
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

use pkms_db::project::graph::Neighbors;

fn connectivity<'a>(edges: &'a [links::Edge<'a>]) -> BTreeMap<&'a Path, Neighbors<'a>> {
    pkms_db::project::graph::connectivity(
        edges
            .iter()
            .filter_map(|edge| Some((edge.source.path, edge.target.as_ref()?.path))),
    )
}

pub(super) fn unique_documents<'a>(
    catalog: &'a Catalog<'a>,
) -> impl Iterator<Item = &'a Document<'a>> {
    let mut seen = BTreeSet::new();
    catalog
        .documents
        .iter()
        .filter(move |doc| seen.insert(doc.path.as_path()))
}

#[derive(Serialize)]
pub(super) struct Summary<'a> {
    pub total_notes: usize,
    pub total_links: usize,
    cross_source_links: usize,
    unresolved_links: usize,
    orphans: usize,
    sources: BTreeMap<&'a str, usize>,
    directories: Vec<DirectoryCount<'a>>,
    disk_size_bytes: usize,
}

#[derive(Serialize)]
struct DirectoryCount<'a> {
    source: &'a str,
    directory: &'a Path,
    count: usize,
}

fn orphan(graph: &BTreeMap<&Path, Neighbors<'_>>, doc: &Document<'_>) -> bool {
    !graph.contains_key(doc.path.as_path())
}

pub(super) fn summary<'a>(catalog: &'a Catalog<'a>, edges: &[links::Edge<'_>]) -> Summary<'a> {
    let graph = connectivity(edges);
    let total_notes = unique_documents(catalog).count();
    let mut sources = BTreeMap::new();
    let mut directories = BTreeMap::new();
    let mut disk_size_bytes = 0;
    for doc in unique_documents(catalog) {
        let source = doc.source.name.as_str();
        *sources.entry(source).or_insert(0) += 1;
        if let Ok(relative) = doc.path.strip_prefix(&doc.source.root) {
            let directory = relative
                .parent()
                .filter(|path| !path.as_os_str().is_empty())
                .unwrap_or_else(|| Path::new("."));
            *directories.entry((source, directory)).or_insert(0) += 1;
        }
        disk_size_bytes += doc.text.len();
    }
    Summary {
        total_notes,
        total_links: graph.values().map(|node| node.outgoing.len()).sum(),
        cross_source_links: edges
            .iter()
            .filter_map(|edge| {
                let target = edge.target.as_ref()?;
                (target.source != edge.source.source && target.path != edge.source.path)
                    .then_some((edge.source.path, target.path))
            })
            .collect::<BTreeSet<_>>()
            .len(),
        unresolved_links: edges.iter().filter(|edge| edge.issue.is_some()).count(),
        orphans: unique_documents(catalog)
            .filter(|doc| {
                orphan(&graph, doc) && pkms_org::parser::find_daily_file_date(&doc.path).is_none()
            })
            .count(),
        sources,
        directories: directories
            .into_iter()
            .map(|((source, directory), count)| DirectoryCount {
                source,
                directory,
                count,
            })
            .collect(),
        disk_size_bytes,
    }
}

#[derive(Serialize)]
struct Hub<'a> {
    #[serde(flatten)]
    location: Destination<'a>,
    degree: usize,
    outgoing: usize,
    incoming: usize,
}

pub(super) fn stats(
    workspace: &Workspace,
    args: &StatsArgs,
    home: Option<&Path>,
    output: &OutputContext,
) -> Result<()> {
    let catalog = catalog::load(workspace)?;
    if args.tags {
        let mut tags = BTreeMap::new();
        for doc in unique_documents(&catalog) {
            for tag in doc.org.filetags.iter().collect::<BTreeSet<_>>() {
                tags.entry(tag)
                    .or_insert_with(Vec::new)
                    .push(doc.destination(1, None));
            }
        }
        if output.is_structured() {
            let tags: Vec<_> = tags.into_iter().map(|(tag, notes)| {
                serde_json::json!({"tag": tag, "count": notes.len(), "notes": notes})
            }).collect();
            return output
                .print_structured(&serde_json::json!({"workspace": workspace.name, "tags": tags}));
        }
        for (tag, notes) in tags {
            println!("{tag}  {}", notes.len());
        }
        return Ok(());
    }
    if args.todos {
        let mut states = BTreeMap::new();
        let mut files_with_todos = 0;
        for doc in unique_documents(&catalog) {
            files_with_todos += usize::from(doc.org.has_todo_headings());
            for heading in &doc.org.headings {
                if let Some(state) = &heading.todo_state {
                    *states.entry(state.to_uppercase()).or_insert(0usize) += 1;
                }
            }
        }
        let total: usize = states.values().sum();
        if output.is_structured() {
            let by_state: Vec<_> = states
                .into_iter()
                .map(|(state, count)| serde_json::json!({"state": state, "count": count}))
                .collect();
            return output.print_structured(&serde_json::json!({
                "workspace": workspace.name, "total_todo_headings": total,
                "files_with_todos": files_with_todos, "by_state": by_state,
            }));
        }
        println!("Total TODO headings: {total}");
        for (state, count) in states {
            println!("{state}  {count}");
        }
        return Ok(());
    }

    if let Some(days) = args.days {
        let minimum = chrono::Utc::now().timestamp() - i64::from(days) * 86_400;
        let entries = unique_documents(&catalog)
            .filter(|doc| {
                let scope = pkms_org::ScopeFilter {
                    modified_since: Some(minimum),
                    ..Default::default()
                };
                scope.matches(&doc.path, &doc.org.filetags, true)
            })
            .map(|doc| doc.destination(1, None))
            .collect::<Vec<_>>();
        if output.is_structured() {
            return output.print_structured(
                &serde_json::json!({"workspace": workspace.name, "recent_notes": entries}),
            );
        }
        for entry in entries {
            println!("{}  {}", entry.title, entry.reference);
        }
        return Ok(());
    }

    let edges = links::collect(&catalog, home);
    if let Some(limit) = args.hubs {
        let graph = connectivity(&edges);
        let mut hubs = unique_documents(&catalog)
            .filter_map(|doc| {
                let neighbors = graph.get(doc.path.as_path())?;
                Some(Hub {
                    location: doc.destination(1, None),
                    degree: neighbors.incoming.union(&neighbors.outgoing).count(),
                    outgoing: neighbors.outgoing.len(),
                    incoming: neighbors.incoming.len(),
                })
            })
            .collect::<Vec<_>>();
        hubs.sort_unstable_by(|a, b| {
            b.degree
                .cmp(&a.degree)
                .then_with(|| a.location.reference.cmp(&b.location.reference))
        });
        hubs.truncate(limit);
        if output.is_ndjson() {
            return output.print_ndjson(&hubs);
        }
        if output.is_structured() {
            return output
                .print_json(&serde_json::json!({"workspace": workspace.name, "hubs": hubs}));
        }
        for hub in hubs {
            println!(
                "{}  {}  {}",
                hub.degree, hub.location.title, hub.location.reference
            );
        }
    } else {
        let stats = summary(&catalog, &edges);
        if output.is_structured() {
            return output.print_structured(&stats);
        }
        println!(
            "Notes: {}
Links: {} ({} cross-source)
Unresolved: {}
Orphans: {}",
            stats.total_notes,
            stats.total_links,
            stats.cross_source_links,
            stats.unresolved_links,
            stats.orphans
        );
        for (source, count) in stats.sources {
            println!("  {source}: {count} documents");
        }
    }
    Ok(())
}

pub(super) fn orphans(
    workspace: &Workspace,
    args: &OrphansArgs,
    home: Option<&Path>,
    output: &OutputContext,
) -> Result<()> {
    let catalog = catalog::load(workspace)?;
    let edges = links::collect(&catalog, home);
    let graph = connectivity(&edges);
    let mut rows = unique_documents(&catalog)
        .filter(|doc| {
            orphan(&graph, doc)
                && scope::for_root(&args.scope, doc.source.root.clone()).matches(
                    &doc.path,
                    &doc.org.filetags,
                    false,
                )
        })
        .map(|doc| doc.destination(1, None))
        .collect::<Vec<_>>();
    let count = rows.len();
    rows.truncate(args.limit.unwrap_or(usize::MAX));
    if output.is_ndjson() {
        return output.print_ndjson(&rows);
    }
    if output.is_structured() {
        return output.print_json(
            &serde_json::json!({"workspace": workspace.name, "count": count, "orphans": rows}),
        );
    }
    for row in rows {
        println!("{}  {}", row.title, row.reference);
    }
    Ok(())
}

#[derive(Serialize)]
struct Suggestion<'a> {
    #[serde(flatten)]
    location: Destination<'a>,
    target_ref: &'a str,
    score: usize,
    reasons: Vec<&'static str>,
    scores: BTreeMap<&'static str, usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    heading_context: Option<&'a str>,
}

pub(super) fn suggest(
    workspace: &Workspace,
    args: &SuggestArgs,
    home: Option<&Path>,
    output: &OutputContext,
) -> Result<()> {
    let targets = super::read_targets(args.target.as_deref(), args.from_stdin)?;
    let catalog = catalog::load(workspace)?;
    let edges = links::collect(&catalog, home);
    let graph = connectivity(&edges);
    let mut reports = Vec::new();
    for (target, _) in targets {
        let selection = catalog::resolve(workspace, &catalog, &target)?;
        let doc = selection.document;
        let headings = catalog::headings(doc, &catalog);
        let heading = headings.iter().find(|heading| {
            heading.line_number == selection.line
                && (selection.fragment.is_some()
                    || selection.id == heading.uuid && selection.id.is_some())
        });
        let location = heading.map_or_else(
            || selection.destination(selection.line),
            |heading| catalog::section_destination(doc, heading),
        );
        let target_name = heading.map_or(doc.title.as_str(), |heading| heading.title);
        let heading_context = heading.map(|heading| heading.title);
        let neighbors = graph.get(doc.path.as_path());
        let target_tags: BTreeSet<_> = doc.org.filetags.iter().collect();
        let target_terms = title_terms(target_name);
        let mut rows = Vec::new();
        for candidate in unique_documents(&catalog) {
            if (candidate.path == doc.path && heading.is_none())
                || (args.exclude_orphans && !graph.contains_key(candidate.path.as_path()))
                || !scope::for_root(&args.scope, candidate.source.root.clone()).matches(
                    &candidate.path,
                    &candidate.org.filetags,
                    false,
                )
            {
                continue;
            }
            let mut scores = BTreeMap::new();
            if neighbors.is_some_and(|node| {
                node.incoming.contains(candidate.path.as_path())
                    || node.outgoing.contains(candidate.path.as_path())
            }) {
                scores.insert("direct link", 12);
            }
            let tags = candidate
                .org
                .filetags
                .iter()
                .filter(|tag| target_tags.contains(tag))
                .count();
            if tags > 0 {
                scores.insert("shared tags", tags * 4);
            }
            let overlap = title_terms(&candidate.title)
                .intersection(&target_terms)
                .count();
            if overlap > 0 {
                scores.insert("shared title terms", overlap);
            }
            if heading.is_some() {
                let body = candidate.text.to_lowercase();
                let overlap = target_terms
                    .iter()
                    .filter(|term| body.contains(term.as_str()))
                    .count();
                if overlap > 0 {
                    scores.insert("heading terms in content", overlap);
                }
            }
            if !scores.is_empty() {
                rows.push(Suggestion {
                    location: candidate.destination(1, None),
                    target_ref: &location.reference,
                    score: scores.values().sum(),
                    reasons: scores.keys().copied().collect(),
                    scores,
                    heading_context,
                });
            }
        }
        rows.sort_unstable_by(|a, b| {
            b.score
                .cmp(&a.score)
                .then_with(|| a.location.reference.cmp(&b.location.reference))
        });
        let total = rows.len();
        if !args.all {
            rows.truncate(args.limit.unwrap_or(10));
        }
        if output.is_ndjson() {
            output.print_ndjson(&rows)?;
        } else if output.is_structured() {
            let mut report =
                serde_json::json!({"target": location, "total": total, "suggestions": rows});
            if !args.all {
                report["showed"] = serde_json::json!(rows.len());
            }
            reports.push(report);
        } else {
            println!("Suggestions for {}", location.reference);
            for row in rows {
                println!(
                    "{}  {}  ({})",
                    row.location.title,
                    row.location.reference,
                    row.reasons.join(", ")
                );
            }
        }
    }
    if output.is_structured() && !output.is_ndjson() {
        output.print_json_adaptive(&reports)?;
    }
    Ok(())
}

fn title_terms(title: &str) -> BTreeSet<String> {
    title
        .split(|c: char| !c.is_alphanumeric())
        .filter(|term| term.chars().count() > 2)
        .map(str::to_lowercase)
        .collect()
}
