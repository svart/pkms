use crate::{
    cli::{Cli, Command},
    config::{
        Config,
        workspace::{Workspace, resolve_linked},
    },
    environment::RuntimeInputs,
    output::OutputContext,
};
use anyhow::{Context, Result, bail, ensure};
use serde::Serialize;
use std::{path::Path, process::ExitCode};

mod analytics;
mod catalog;
mod checks;
mod links;
mod mentions;
mod resolve;
#[cfg(feature = "rag")]
mod retrieval;
#[cfg(feature = "web")]
mod web;

pub(crate) fn catalog_scope(command: &Command) -> bool {
    if matches!(command, Command::Check(args) if args.path_prefix.is_some()) {
        return true;
    }
    #[cfg(feature = "web")]
    if matches!(command, Command::Serve(_)) {
        return true;
    }
    matches!(
        command,
        Command::Query(_)
            | Command::Resolve(_)
            | Command::Get(_)
            | Command::Open(_)
            | Command::Stats(_)
            | Command::Orphans(_)
            | Command::Suggest(_)
            | Command::Mentions(_)
            | Command::Path(_)
    )
}

pub(crate) fn implicit_scope(cli: &Cli) -> bool {
    match &cli.command {
        Command::Info
        | Command::Query(_)
        | Command::Resolve(_)
        | Command::Get(_)
        | Command::Open(_)
        | Command::Path(_)
        | Command::Validate(_)
        | Command::Stats(_)
        | Command::Orphans(_)
        | Command::Suggest(_)
        | Command::Mentions(_) => true,
        Command::Check(args) => !args.remote_file_links,
        #[cfg(not(feature = "rag"))]
        Command::Tags(_) => true,
        #[cfg(feature = "rag")]
        Command::Tags(args) => args.command.is_none(),
        #[cfg(feature = "rag")]
        Command::Rag(args) => match &args.command {
            crate::cli::RagCommand::Status(args) => args.rag_db.is_none(),
            crate::cli::RagCommand::Search(args) => args.rag_db.is_none(),
            crate::cli::RagCommand::Retrieve(args) => args.rag_db.is_none(),
            _ => false,
        },
        _ => false,
    }
}

pub(crate) fn select(
    cli: &Cli,
    config: &Config,
    runtime: &RuntimeInputs,
    project_root: Option<&Path>,
) -> Result<Option<Workspace>> {
    let config_dir = runtime
        .config_dir
        .as_deref()
        .context("Could not find XDG config directory")?;
    if cli.workspace.is_none() && catalog_scope(&cli.command) {
        let root = config
            .clone()
            .resolve(
                cli.db.clone().or_else(|| project_root.map(Path::to_owned)),
                runtime.clone(),
            )?
            .db_root;
        return resolve_linked(config, config_dir, runtime, None, Some(&root));
    }
    if let Some(workspace) = resolve_linked(
        config,
        config_dir,
        runtime,
        cli.workspace.as_deref(),
        project_root,
    )? {
        return Ok(Some(workspace));
    }
    cli.workspace
        .as_deref()
        .map(|name| Workspace::resolve(config, name, config_dir))
        .transpose()
}

pub(crate) fn run(
    cli: &Cli,
    workspace: &Workspace,
    config: &Config,
    runtime: &RuntimeInputs,
    output: &OutputContext,
) -> Result<ExitCode> {
    #[cfg(not(any(feature = "rag", feature = "web")))]
    let _ = config;
    let home = runtime.home_dir.as_deref();
    match &cli.command {
        Command::Info => {
            if output.is_structured() {
                output.print_structured(workspace)?;
            } else {
                println!("Workspace {} (home: {})", workspace.name, workspace.home);
                for source in &workspace.sources {
                    println!(
                        "  {}: {} via {}",
                        source.name,
                        source.root.display(),
                        source.via.join(" -> ")
                    );
                    if let Some(error) = &source.unavailable {
                        println!("    unavailable: {error}");
                    }
                }
            }
        }
        Command::Query(args) => query(workspace, args, output)?,
        Command::Resolve(args) => resolve::run(workspace, args, output)?,
        Command::Get(args) => get(workspace, args, runtime.home_dir.as_deref(), output)?,
        Command::Open(args) => open(workspace, args, output)?,
        Command::Path(args) => path(workspace, args, runtime.home_dir.as_deref(), output)?,
        Command::Check(args) => return checks::check(workspace, args, home, output),
        Command::Validate(args) => checks::validate(workspace, args, home, output)?,
        Command::Stats(args) => analytics::stats(workspace, args, home, output)?,
        Command::Orphans(args) => analytics::orphans(workspace, args, home, output)?,
        Command::Suggest(args) => analytics::suggest(workspace, args, home, output)?,
        Command::Mentions(args) => mentions::run(workspace, args, home, output)?,
        Command::Tags(args) => tags(workspace, args, output)?,
        #[cfg(feature = "rag")]
        Command::Rag(args) => retrieval::run(workspace, config, runtime, &args.command, output)?,
        #[cfg(feature = "web")]
        Command::Serve(args) => web::serve(workspace, config, runtime, args, output)?,
        command => bail!("'{}' does not support --workspace", command.name()),
    }
    Ok(ExitCode::SUCCESS)
}

fn tags(workspace: &Workspace, args: &crate::cli::TagsArgs, output: &OutputContext) -> Result<()> {
    #[cfg(not(feature = "rag"))]
    let _ = args;
    #[cfg(feature = "rag")]
    ensure!(
        args.command.is_none(),
        "Run tag suggestions against a single owning Org database"
    );
    let catalog = catalog::load(workspace)?;
    let tags = pkms_db::commands::tags::summarize(
        analytics::unique_documents(&catalog).map(|doc| &doc.org),
    );
    if output.is_ndjson() {
        output.print_ndjson(&tags.tags)
    } else if output.is_structured() {
        output.print_json(&tags)
    } else {
        println!("{}", pkms_db::commands::tags::render_text(&tags));
        Ok(())
    }
}

fn path(
    workspace: &Workspace,
    args: &crate::cli::PathArgs,
    home: Option<&std::path::Path>,
    output: &OutputContext,
) -> Result<()> {
    let catalog = catalog::load(workspace)?;
    let from = catalog::resolve(workspace, &catalog, &args.from)?;
    let to = catalog::resolve(workspace, &catalog, &args.to)?;
    let edges = links::collect(&catalog, home);
    let start = from.destination(from.line);
    let route = links::shortest_path(&edges, &start, &to.document.path);
    if output.is_structured() {
        output.print_structured(&serde_json::json!({
            "from": args.from,
            "to": args.to,
            "found": !route.is_empty(),
            "hops": route.len().saturating_sub(1),
            "path": route,
        }))?;
    } else if route.is_empty() {
        println!("No path found between {} and {}", args.from, args.to);
    } else {
        println!(
            "Shortest path between {:?} and {:?}",
            from.document.title, to.document.title
        );
        println!("{} hop(s)", route.len().saturating_sub(1));
        for location in route {
            println!(
                "{}  {}:{}",
                location.title, location.reference, location.line
            );
        }
    }
    Ok(())
}

fn slice_is_empty<T>(slice: &&[T]) -> bool {
    slice.is_empty()
}

#[derive(Serialize)]
struct Hit<'a> {
    #[serde(flatten)]
    destination: catalog::Destination<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    text: Option<&'a str>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    content_matches: Vec<ContentMatch<'a>>,
    content_matches_total: usize,
    #[serde(skip_serializing_if = "slice_is_empty")]
    filetags: &'a [String],
    matches: Vec<&'static str>,
    score: usize,
}

#[derive(Serialize)]
struct ContentMatch<'a> {
    line: usize,
    text: &'a str,
    #[serde(skip_serializing_if = "Option::is_none")]
    heading: Option<&'a str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pdf: Option<PdfMatch<'a>>,
}

#[derive(Clone, Copy, Serialize)]
struct PdfMatch<'a> {
    path: &'a Path,
    page: usize,
}

fn content_matches<'a>(
    doc: &'a catalog::Document<'_>,
    project: &'a pkms_db::project::Project,
    term: &str,
    limit: usize,
) -> (Vec<ContentMatch<'a>>, usize) {
    let relative = doc.path.strip_prefix(&doc.source.root).unwrap_or(&doc.path);
    let path = relative.to_str().unwrap_or_default();
    let mut headings = project.headings(path).peekable();
    let mut heading = None;
    let mut pdf = None;
    let mut matches = Vec::new();
    let mut total = 0;
    for (index, text) in doc.text.lines().enumerate() {
        let line = index + 1;
        if let Some(section) = headings.next_if(|section| section.line == line) {
            heading = Some(section.title);
        }
        let trimmed = text.trim();
        if trimmed.starts_with("[[pdf:") && trimmed.ends_with("]]") {
            pdf = project
                .pdf_marker_location(path, trimmed)
                .filter(|(path, _)| doc.source.includes(path))
                .map(|(path, page)| PdfMatch { path, page });
        }
        if text.to_lowercase().contains(term) {
            total += 1;
            if matches.len() < limit {
                matches.push(ContentMatch {
                    line,
                    text,
                    heading,
                    pdf,
                });
            }
        }
    }
    (matches, total)
}

fn query(
    workspace: &Workspace,
    args: &crate::cli::QueryArgs,
    output: &OutputContext,
) -> Result<()> {
    let terms = args
        .terms
        .as_deref()
        .filter(|terms| !terms.trim().is_empty())
        .context("No search terms specified. Provide terms")?;
    let term = terms.to_lowercase();
    if let Some(source) = &args.source {
        ensure!(
            workspace.sources.iter().any(|entry| &entry.name == source),
            "Source '{source}' is outside workspace '{}'",
            workspace.name
        );
    }
    let restricted = args.title || args.tags || args.content;
    let catalog = catalog::load_where(workspace, |source| {
        args.source.as_ref().is_none_or(|name| name == &source.name)
    })?;
    let words: Vec<_> = term.split_whitespace().collect();
    let mut hits = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for doc in &catalog.documents {
        let scope = super::scope::for_root(&args.scope, doc.source.root.clone());
        if !scope.matches(&doc.path, &doc.org.filetags, true)
            || (args.todos && !doc.org.has_todo_headings())
        {
            continue;
        }
        let mut matches = Vec::new();
        let mut score = 0;
        if !restricted || args.title {
            let count_words = |value: &str| {
                let value = value.to_lowercase();
                words.iter().filter(|word| value.contains(**word)).count()
            };
            for (field, values, weight) in [
                ("title", std::slice::from_ref(&doc.title), 10),
                ("alias", doc.org.aliases.as_slice(), 10),
                ("ref", doc.org.roam_refs.as_slice(), 6),
            ] {
                let count = values
                    .iter()
                    .map(|value| {
                        let count = count_words(value);
                        if field == "ref" {
                            usize::from(count > 0)
                        } else {
                            count
                        }
                    })
                    .sum::<usize>();
                if count > 0 {
                    matches.push(field);
                    score += count * weight;
                }
            }
        }
        if !restricted || args.tags {
            for (field, values) in [
                ("tag", &doc.org.filetags),
                ("category", &doc.org.categories),
            ] {
                let count = values
                    .iter()
                    .filter(|value| words.iter().any(|word| value.contains(*word)))
                    .count();
                if count > 0 {
                    matches.push(field);
                    score += count * 5;
                }
            }
        }
        if !restricted
            && doc
                .path
                .strip_prefix(&doc.source.root)
                .is_ok_and(|path| path.to_string_lossy().to_lowercase().contains(&term))
        {
            matches.push("path");
            score += 5;
        }
        let (content_matches, content_matches_total) = if !restricted || args.content {
            let limit = if args.all_matches {
                usize::MAX
            } else {
                args.max_matches_per_note.unwrap_or(3)
            };
            content_matches(
                doc,
                &catalog.projects[doc.source.name.as_str()],
                &term,
                limit,
            )
        } else {
            (Vec::new(), 0)
        };
        let matching_headings: Vec<_> = if args.title {
            catalog::headings(doc, &catalog)
                .into_iter()
                .filter(|heading| {
                    heading.title != doc.title && heading.title.to_lowercase().contains(&term)
                })
                .collect()
        } else {
            Vec::new()
        };
        if content_matches_total > 0 {
            matches.push("content");
        }
        if (!matches.is_empty() || !matching_headings.is_empty()) && seen.insert(&doc.path) {
            if !matches.is_empty() {
                let (line, text) = content_matches
                    .first()
                    .map_or((1, None), |found| (found.line, Some(found.text)));
                hits.push(Hit {
                    destination: doc.destination(line, None),
                    text,
                    content_matches,
                    content_matches_total,
                    filetags: &doc.org.filetags,
                    matches,
                    score: score.max(1),
                });
            }
            hits.extend(matching_headings.iter().map(|heading| Hit {
                destination: catalog::section_destination(doc, heading),
                text: None,
                content_matches: Vec::new(),
                content_matches_total: 0,
                filetags: &doc.org.filetags,
                matches: vec!["heading"],
                score: 9,
            }));
        }
    }
    hits.sort_by(|a, b| {
        b.score
            .cmp(&a.score)
            .then_with(|| a.destination.reference.cmp(&b.destination.reference))
    });
    let total_results = hits.len();
    if let Some(limit) = args.limit {
        hits.truncate(limit);
    }
    if output.is_ndjson() {
        output.print_ndjson(&hits)?;
    } else if output.is_structured() {
        output.print_json(
            &serde_json::json!({"query": terms, "total_results": total_results, "showed": hits.len(), "results": hits}),
        )?;
    } else {
        println!("Results: {total_results}");
        for hit in hits {
            println!(
                "{}  {}:{}",
                hit.destination.title, hit.destination.reference, hit.destination.line
            );
            if !hit.matches.is_empty() {
                println!("  Matches: {}", hit.matches.join(", "));
            }
            let remaining = hit.content_matches_total - hit.content_matches.len();
            for found in hit.content_matches {
                println!("  {}  {}", found.line, found.text);
                if let Some(pdf) = found.pdf {
                    println!("    {}#page={}", pdf.path.display(), pdf.page);
                }
            }
            if remaining > 0 {
                println!("  ... and {remaining} more");
            }
        }
    }
    Ok(())
}

#[derive(Serialize)]
struct DocumentOutput<'a> {
    #[serde(flatten)]
    destination: catalog::Destination<'a>,
    #[serde(skip_serializing_if = "Option::is_none")]
    content: Option<std::borrow::Cow<'a, str>>,
    estimated_tokens: usize,
    #[serde(skip_serializing_if = "Option::is_none")]
    headings: Option<Vec<catalog::OutlineHeading<'a>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    links: Option<Vec<&'a links::Edge<'a>>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    backlinks: Option<Vec<&'a links::Edge<'a>>>,
    #[serde(skip_serializing_if = "slice_is_empty")]
    filetags: &'a [String],
    #[serde(skip_serializing_if = "slice_is_empty")]
    categories: &'a [String],
}

fn get(
    workspace: &Workspace,
    args: &crate::cli::GetArgs,
    home: Option<&std::path::Path>,
    output: &OutputContext,
) -> Result<()> {
    let targets = read_targets(args.target.as_deref(), args.from_stdin)?;
    let catalog = catalog::load_where(workspace, |source| {
        args.links
            || targets
                .iter()
                .any(|(target, _)| catalog::target_parts(workspace, target).0 == source.name)
    })?;
    let edges = args.links.then(|| links::collect(&catalog, home));
    let items = targets
        .iter()
        .map(|(target, position)| {
            let selection = catalog::resolve(workspace, &catalog, target)?;
            let doc = selection.document;
            ensure!(
                args.heading.is_none() || selection.fragment.is_none(),
                "Choose a section using either the target fragment or --heading"
            );
            let headings =
                if args.heading.is_some() || args.headings || selection.fragment.is_some() {
                    catalog::headings(doc, &catalog)
                } else {
                    Vec::new()
                };
            let section = if let Some(title) = &args.heading {
                let mut matching = headings
                    .iter()
                    .enumerate()
                    .filter(|(_, heading)| heading.title == title);
                let found = matching
                    .next()
                    .with_context(|| format!("Heading not found: {title}"))?;
                ensure!(matching.next().is_none(), "Ambiguous heading: {title}");
                Some(found)
            } else {
                selection.fragment.as_ref().and_then(|_| {
                    headings
                        .iter()
                        .enumerate()
                        .find(|(_, heading)| heading.line_number == selection.line)
                })
            };
            let (line, content) = if let Some((index, heading)) = section {
                let end = headings[index + 1..]
                    .iter()
                    .find(|entry| entry.level <= heading.level);
                let length =
                    end.map_or(usize::MAX, |entry| entry.line_number - heading.line_number);
                let text = doc
                    .text
                    .split_inclusive('\n')
                    .skip(heading.line_number - 1)
                    .take(length)
                    .collect::<String>();
                (heading.line_number, std::borrow::Cow::Owned(text))
            } else {
                (
                    position.unwrap_or(selection.line),
                    std::borrow::Cow::Borrowed(doc.text.as_str()),
                )
            };
            let estimated_tokens = pkms_tokens::count_tokens(&content, args.encoding);
            Ok(DocumentOutput {
                destination: selection.destination(line),
                content: (!args.no_content).then_some(content),
                estimated_tokens,
                filetags: &doc.org.filetags,
                categories: &doc.org.categories,
                headings: args.headings.then_some(headings),
                links: edges.as_ref().map(|edges| {
                    edges
                        .iter()
                        .filter(|edge| edge.source.path == doc.path)
                        .collect()
                }),
                backlinks: edges.as_ref().map(|edges| {
                    edges
                        .iter()
                        .filter(|edge| {
                            edge.target
                                .as_ref()
                                .is_some_and(|target| target.path == doc.path)
                        })
                        .collect()
                }),
            })
        })
        .collect::<Result<Vec<_>>>()?;
    print_documents(output, items)
}

fn read_targets(target: Option<&str>, from_stdin: bool) -> Result<Vec<(String, Option<usize>)>> {
    let targets = if from_stdin || (target.is_none() && crate::util::is_stdin_piped()) {
        crate::util::read_stdin_ndjson_raw()?
            .into_iter()
            .map(|record| {
                let target = record
                    .get("ref")
                    .or_else(|| record.get("uuid"))
                    .or_else(|| record.get("path"))
                    .and_then(|value| value.as_str())
                    .map(str::to_owned)
                    .context("Expected an NDJSON record with a ref, uuid, or path")?;
                let line = record
                    .get("line")
                    .or_else(|| record.get("start_line"))
                    .and_then(serde_json::Value::as_u64)
                    .and_then(|line| usize::try_from(line).ok())
                    .filter(|line| *line > 0);
                Ok((target, line))
            })
            .collect::<Result<Vec<_>>>()?
    } else {
        vec![(
            target
                .context("Provide a target or use --from-stdin")?
                .to_owned(),
            None,
        )]
    };
    ensure!(!targets.is_empty(), "No targets found on stdin");
    Ok(targets)
}

fn print_documents(output: &OutputContext, items: Vec<DocumentOutput<'_>>) -> Result<()> {
    if output.is_ndjson() {
        output.print_ndjson(&items)?;
    } else if output.is_structured() {
        output.print_json_adaptive(&items)?;
    } else {
        for item in items {
            println!("Note: {}", item.destination.title);
            println!("  {}", item.destination.reference);
            if let Some(content) = item.content {
                println!("--- Content ---");
                print!("{content}");
                if !content.ends_with('\n') {
                    println!();
                }
            }
            if let Some(headings) = item.headings {
                for heading in headings {
                    let mark = if heading.org.is_some() { "*" } else { "#" };
                    println!("{} {}", mark.repeat(heading.level), heading.title);
                    if let Some(uuid) = heading.uuid {
                        println!("  UUID: {uuid}");
                    }
                }
            }
            if let Some(links) = item.links {
                for edge in links {
                    if let Some(target) = &edge.target {
                        println!("  → {}:{}", target.reference, target.line);
                    } else if let Some(issue) = edge.issue {
                        println!("  → {} ({issue})", edge.declared_target);
                    }
                }
            }
            if let Some(backlinks) = item.backlinks {
                for edge in backlinks {
                    println!("  ← {}:{}", edge.source.reference, edge.source.line);
                }
            }
        }
    }
    Ok(())
}

fn open(workspace: &Workspace, args: &crate::cli::OpenArgs, output: &OutputContext) -> Result<()> {
    let targets = read_targets(args.target.target.as_deref(), args.target.from_stdin)?;
    let catalog = catalog::load_where(workspace, |source| {
        targets
            .iter()
            .any(|(target, _)| catalog::target_parts(workspace, target).0 == source.name)
    })?;
    let destinations = targets
        .iter()
        .map(|(target, position)| {
            let selection = catalog::resolve(workspace, &catalog, target)?;
            Ok(selection.destination(position.unwrap_or(selection.line)))
        })
        .collect::<Result<Vec<_>>>()?;
    for location in &destinations {
        let editor_target = crate::editor::EditorTarget {
            path: location.path.to_owned(),
            line_number: location.line,
            title: location.title.to_owned(),
        };
        crate::editor::open_checked(&args.editor, &editor_target)?;
    }
    if output.is_ndjson() {
        output.print_ndjson(&destinations)
    } else if output.is_structured() {
        output.print_json_adaptive(&destinations)
    } else {
        for location in &destinations {
            println!(
                "Opened {} (line {})",
                location.path.display(),
                location.line
            );
        }
        Ok(())
    }
}
