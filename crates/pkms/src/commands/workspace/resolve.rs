use super::catalog::{self, Destination, Document};
use crate::{
    cli::ResolveArgs, commands::scope, config::workspace::Workspace, output::OutputContext,
};
use anyhow::{Result, ensure};
use pkms_db::commands::resolve::{MatchKind, title_match_kind};
use serde::Serialize;
use std::collections::HashSet;

#[derive(Serialize)]
struct Match<'a> {
    #[serde(flatten)]
    destination: Destination<'a>,
    filetags: &'a [String],
    categories: &'a [String],
    aliases: &'a [String],
    has_todos: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    matched_query: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    match_kind: Option<MatchKind>,
}

pub(super) fn run(workspace: &Workspace, args: &ResolveArgs, output: &OutputContext) -> Result<()> {
    let uuid = args.uuid.as_ref().map(|value| {
        let (source, id) = catalog::target_parts(workspace, value);
        (source, id.to_lowercase())
    });
    if let Some((source, _)) = &uuid {
        ensure!(
            workspace
                .sources
                .iter()
                .any(|candidate| candidate.name == *source),
            "Source '{source}' is outside workspace '{}'",
            workspace.name
        );
    }
    let catalog = catalog::load_where(workspace, |source| {
        uuid.as_ref()
            .is_none_or(|(requested, _)| source.name == *requested)
    })?;
    let mut candidates: Vec<_> = super::analytics::unique_documents(&catalog)
        .filter_map(|doc| {
            let scope = scope::for_root(&args.scope, doc.source.root.clone());
            if !scope.matches(&doc.path, &doc.org.filetags, true)
                || (args.todos && !doc.org.has_todo_headings())
                || args.tags.as_ref().is_some_and(|tags| {
                    !tags.iter().any(|tag| {
                        doc.org
                            .filetags
                            .iter()
                            .chain(&doc.org.categories)
                            .any(|value| value.contains(tag))
                    })
                })
            {
                return None;
            }
            let (id, line) = if let Some((_, id)) = &uuid {
                let matching = |candidate: &str| candidate.to_lowercase().contains(id);
                let found = doc
                    .id_entries()
                    .find(|(candidate, _)| matching(candidate))?;
                (Some(found.0), found.1)
            } else {
                (None, 1)
            };
            Some((doc, id, line))
        })
        .collect();
    candidates.sort_unstable_by(|a, b| {
        (&a.0.title, &a.0.source.name, &a.0.path).cmp(&(&b.0.title, &b.0.source.name, &b.0.path))
    });
    let mut rows = Vec::new();
    let mut total = 0;
    let limit = args.limit.unwrap_or(usize::MAX);
    if args.title.is_empty() {
        total = candidates.len();
        rows.extend(
            candidates
                .into_iter()
                .take(limit)
                .map(|(doc, id, line)| item(doc, id, line, None)),
        );
    } else {
        let weakest = if args.exact {
            MatchKind::Alias
        } else if args.word {
            MatchKind::Word
        } else {
            MatchKind::Substring
        };
        for term in &args.title {
            let mut matching: Vec<_> = candidates
                .iter()
                .filter_map(|&(doc, id, line)| {
                    let quality = title_match_kind(&doc.title, &doc.org.aliases, term)?;
                    (quality <= weakest).then(|| item(doc, id, line, Some((term, quality))))
                })
                .collect();
            if uuid.is_none() && !args.todos {
                for &(doc, _, _) in &candidates {
                    for heading in catalog::headings(doc, &catalog) {
                        if heading.title != doc.title
                            && let Some(quality) = title_match_kind(heading.title, &[], term)
                            && quality <= weakest
                        {
                            let mut row = item(
                                doc,
                                heading.uuid,
                                heading.line_number,
                                Some((term, quality)),
                            );
                            row.destination = catalog::section_destination(doc, &heading);
                            matching.push(row);
                        }
                    }
                }
            }
            matching.sort_by_key(|row| row.match_kind);
            total += matching.len();
            rows.extend(matching.into_iter().take(limit));
        }
    }
    if output.is_ndjson() {
        if let Some(fields) = &args.fields {
            let fields: HashSet<_> = fields
                .iter()
                .cloned()
                .chain(["ref".to_owned(), "source".to_owned(), "line".to_owned()])
                .collect();
            for row in rows {
                let value = pkms_db::commands::resolve::filter_fields(
                    &serde_json::to_value(row)?,
                    Some(&fields),
                );
                output.print_json_line(&value)?;
            }
        } else {
            output.print_ndjson(&rows)?;
        }
    } else if output.is_structured() {
        let query = if args.title.is_empty() {
            args.uuid.as_deref().unwrap_or("tags").to_owned()
        } else {
            args.title.join(" | ")
        };
        output.print_json(&serde_json::json!({"query": query, "total": total, "showed": rows.len(), "results": rows}))?;
    } else {
        for row in rows {
            println!(
                "{}  {}:{}",
                row.destination.title, row.destination.reference, row.destination.line
            );
        }
    }
    Ok(())
}

fn item<'a>(
    doc: &'a Document<'a>,
    id: Option<&'a str>,
    line: usize,
    matched: Option<(&'a str, MatchKind)>,
) -> Match<'a> {
    let mut destination = doc.destination(line, None);
    if id.is_some() {
        destination.uuid = id;
    }
    Match {
        destination,
        filetags: &doc.org.filetags,
        categories: &doc.org.categories,
        aliases: &doc.org.aliases,
        has_todos: doc.org.has_todo_headings(),
        matched_query: matched.map(|(query, _)| query),
        match_kind: matched.map(|(_, kind)| kind),
    }
}
