use super::{
    analytics,
    catalog::{self, Destination, Document},
    links,
};
use crate::{cli::MentionsArgs, config::workspace::Workspace, output::OutputContext};
use anyhow::{Result, ensure};
use pkms_org::{
    NoteId,
    mentions::{MentionKind, MentionMatcher},
    parser::find_daily_file_date,
};
use serde::Serialize;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

#[derive(Serialize)]
struct Mention<'a> {
    #[serde(flatten)]
    target: Destination<'a>,
    source_location: Option<Destination<'a>>,
    match_line: usize,
    col: usize,
    phrase: String,
    #[serde(rename = "match")]
    kind: MentionKind,
    already_linked: bool,
}

type NamedDocument<'a> = (&'a Document<'a>, usize);

pub(super) fn run(
    workspace: &Workspace,
    args: &MentionsArgs,
    home: Option<&Path>,
    output: &OutputContext,
) -> Result<()> {
    ensure!(
        !(args.incoming && args.target == "-"),
        "--incoming needs a document target"
    );
    let catalog = catalog::load(workspace)?;
    let edges = links::collect(&catalog, home);
    let linked: BTreeSet<_> = edges
        .iter()
        .filter_map(|edge| Some((edge.source.path, edge.target.as_ref()?.path)))
        .collect();
    let selected = if args.target == "-" {
        None
    } else {
        let selection = catalog::resolve(workspace, &catalog, &args.target)?;
        Some((selection.document, selection.line))
    };

    let mut names = BTreeMap::new();
    if args.incoming {
        if let Some((doc, line)) = selected {
            names.insert(doc.destination(line, None).reference, (doc, line));
        }
    } else {
        for doc in analytics::unique_documents(&catalog) {
            if args.with_dailies || find_daily_file_date(&doc.path).is_none() {
                names.insert(doc.destination(1, None).reference, (doc, 1));
            }
        }
    }
    let matcher = MentionMatcher::new(names.iter().flat_map(|(reference, &(doc, line))| {
        let title = doc
            .org
            .headings
            .iter()
            .find(|heading| heading.line_number == line && line > 1)
            .map_or(doc.title.as_str(), |heading| heading.title.as_str());
        let aliases: &[String] = if line == 1 { &doc.org.aliases } else { &[] };
        std::iter::once((title, MentionKind::Title))
            .chain(
                aliases
                    .iter()
                    .map(|alias| (alias.as_str(), MentionKind::Alias)),
            )
            .filter(move |(name, _)| args.incoming || name.trim().chars().count() >= 3)
            .map(move |(name, kind)| (name, NoteId::new(reference), kind))
    }));

    let mut rows = Vec::new();
    if args.incoming {
        for doc in analytics::unique_documents(&catalog) {
            if selected.is_some_and(|(target, _)| target.path != doc.path) {
                rows.extend(scan(&matcher, &names, &linked, Some(doc), 0, &doc.text));
            }
        }
    } else if let Some((doc, line)) = selected {
        let offset = line.saturating_sub(1);
        let text = if let Some(heading) = doc
            .org
            .headings
            .iter()
            .find(|heading| heading.line_number == line && line > 1)
        {
            let end = pkms_org::org_edit::parsed_heading_subtree_end_index(
                &doc.org.headings,
                heading,
                doc.text.lines().count(),
            );
            doc.text
                .lines()
                .skip(offset)
                .take(end.saturating_sub(offset))
                .collect::<Vec<_>>()
                .join("\n")
        } else {
            doc.text.clone()
        };
        rows.extend(scan(&matcher, &names, &linked, Some(doc), offset, &text));
    } else {
        let text = std::io::read_to_string(std::io::stdin())?;
        rows.extend(scan(&matcher, &names, &linked, None, 0, &text));
    }
    if output.is_ndjson() {
        output.print_ndjson(&rows)
    } else if output.is_structured() {
        output.print_json(&serde_json::json!({
            "workspace": workspace.name,
            "mode": if args.incoming {"incoming"} else {"outgoing"},
            "count": rows.len(),
            "mentions": rows,
        }))
    } else {
        for row in rows {
            let source = row
                .source_location
                .map_or_else(|| "stdin".to_owned(), |location| location.reference);
            println!(
                "{source}:{}:{} → {} ({})",
                row.match_line, row.col, row.target.reference, row.phrase
            );
        }
        Ok(())
    }
}

fn scan<'a>(
    matcher: &MentionMatcher,
    names: &BTreeMap<String, NamedDocument<'a>>,
    linked: &BTreeSet<(&Path, &Path)>,
    source: Option<&'a Document<'a>>,
    offset: usize,
    content: &str,
) -> Vec<Mention<'a>> {
    let mut mentions = Vec::new();
    for hit in matcher.find_mentions(content) {
        let line = offset + hit.line;
        for matched in hit.targets {
            let (doc, target_line) = names[matched.uuid.as_str()];
            if source.is_some_and(|file| file.path == doc.path) {
                continue;
            }
            mentions.push(Mention {
                target: doc.destination(target_line, None),
                source_location: source.map(|file| file.destination(line, None)),
                match_line: line,
                col: hit.col,
                phrase: hit.phrase.clone(),
                kind: matched.kind,
                already_linked: source.is_some_and(|file| {
                    linked.contains(&(file.path.as_path(), doc.path.as_path()))
                }),
            });
        }
    }
    mentions
}
