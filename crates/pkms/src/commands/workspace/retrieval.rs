use super::catalog::{self, Document};
use crate::{
    cli::{RagCommand, RagRetrieveMode, ScopeArgs},
    commands::{rag, scope},
    config::{
        Config, ResolvedConfig,
        workspace::{SourceKind, Workspace, WorkspaceSource},
    },
    environment::RuntimeInputs,
    output::OutputContext,
};
use anyhow::{Context, Result, bail, ensure};
use pkms_rag::{
    EmbeddingProviderConfig, IndexedNote, RagReadSnapshot, RetrieveMode, RetrieveRequest,
    RetrieveResult, SearchResult,
};
use serde::Serialize;
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
};

#[derive(Serialize)]
struct IndexStatus<'a> {
    source: &'a str,
    db_path: PathBuf,
    index_exists: bool,
    last_indexed_at: Option<i64>,
    mode: RetrieveMode,
    indexed_notes: usize,
    missing_notes: usize,
    changed_notes: usize,
    outside_scope_notes: usize,
}

#[derive(Serialize)]
struct Hit<'a> {
    #[serde(rename = "ref")]
    reference: String,
    source: &'a str,
    line: u32,
    mode: RetrieveMode,
    #[serde(skip_serializing_if = "Option::is_none")]
    pdf: Option<PdfLocation<'a>>,
    #[serde(flatten)]
    passage: RetrieveResult,
}

#[derive(Serialize)]
struct PdfLocation<'a> {
    path: &'a Path,
    page: usize,
}

enum Request<'a> {
    Status,
    Search(&'a crate::cli::RagSearchArgs),
    Retrieve(&'a crate::cli::RagRetrieveArgs),
}

impl Request<'_> {
    fn terms(&self, default_limit: usize) -> Option<(&str, usize, &ScopeArgs)> {
        match self {
            Self::Status => None,
            Self::Search(args) => Some((&args.query, args.limit, &args.scope)),
            Self::Retrieve(args) => Some((
                &args.query,
                args.limit.unwrap_or(default_limit),
                &args.scope,
            )),
        }
    }

    fn mode(&self, default: RagRetrieveMode) -> RetrieveMode {
        match self {
            Self::Search(_) => RetrieveMode::Bm25,
            Self::Retrieve(args) => rag::retrieve_mode(args.mode.unwrap_or(default)),
            Self::Status => rag::retrieve_mode(default),
        }
    }

    fn budget(&self, default_budget: usize) -> Option<usize> {
        match self {
            Self::Retrieve(args) => Some(args.max_token_budget.unwrap_or(default_budget)),
            _ => None,
        }
    }
}

pub(super) fn run(
    workspace: &Workspace,
    config: &Config,
    runtime: &RuntimeInputs,
    command: &RagCommand,
    output: &OutputContext,
) -> Result<()> {
    let (request, index_override) = match command {
        RagCommand::Status(args) => (Request::Status, &args.rag_db),
        RagCommand::Search(args) => (Request::Search(args), &args.rag_db),
        RagCommand::Retrieve(args) => (Request::Retrieve(args), &args.rag_db),
        _ => bail!(
            "Workspace RAG supports status, search, and retrieve. Run index or ingest against a single source."
        ),
    };
    ensure!(
        index_override.is_none(),
        "Use rag_db on each workspace source instead of --rag-db"
    );
    let home = workspace
        .sources
        .iter()
        .find(|source| source.name == workspace.home)
        .context("Workspace has no home source")?;
    let settings = crate::config::project::ProjectConfig::load(&home.root)?.rag;
    let default_limit = settings.limit.map_or(10, std::num::NonZeroUsize::get);
    let default_budget = settings
        .max_token_budget
        .map_or(4000, std::num::NonZeroUsize::get);
    let catalog = catalog::load(workspace)?;
    let mut statuses = Vec::new();
    let mut candidates = Vec::new();
    for (source_order, source) in workspace.sources.iter().enumerate() {
        let source_config = if source.kind == SourceKind::Project {
            Config::default()
        } else {
            config.clone()
        }
        .resolve(Some(source.root.clone()), runtime.clone())?;
        let plan = IndexPlan::new(source, config, &source_config)?;
        let (status, hits) = read_source(
            source,
            &plan,
            &source_config,
            &catalog,
            &request,
            default_limit,
        )
        .with_context(|| format!("Cannot read index for source '{}'", source.name))?;
        statuses.push(status);
        candidates.extend(
            hits.into_iter()
                .enumerate()
                .map(|(rank, hit)| (rank, source_order, hit)),
        );
    }

    let Some((query, limit, _)) = request.terms(default_limit) else {
        return print_status(output, &statuses);
    };
    candidates.sort_by_key(|(rank, order, _)| (*rank, *order));
    let mut used = 0usize;
    let mut seen = HashSet::new();
    let results: Vec<_> = candidates
        .into_iter()
        .map(|(_, _, hit)| hit)
        .filter(|hit| {
            let item = &hit.passage.result;
            let tokens =
                pkms_tokens::count_tokens(&item.text, pkms_tokens::Encoding::Cl100kBase).max(1);
            let next = used.saturating_add(tokens);
            if request
                .budget(default_budget)
                .is_some_and(|budget| next > budget)
                || !seen.insert((item.path.clone(), item.start_line, item.end_line))
            {
                return false;
            }
            used = next;
            true
        })
        .take(limit)
        .collect();
    if output.is_ndjson() {
        print_diagnostics(&statuses);
        output.print_ndjson(&results)
    } else if output.is_structured() {
        output.print_json(&serde_json::json!({
            "query": query, "sources": statuses, "results": results, "tokens": used,
        }))
    } else {
        print_diagnostics(&statuses);
        for hit in results {
            println!(
                "[{}:{}] {}\n{}",
                hit.reference, hit.line, hit.passage.result.title, hit.passage.result.text
            );
        }
        Ok(())
    }
}

struct IndexPlan {
    path: PathBuf,
    default_mode: RagRetrieveMode,
    project: Option<crate::config::project::ProjectRagConfig>,
}

impl IndexPlan {
    fn new(source: &WorkspaceSource, user: &Config, config: &ResolvedConfig) -> Result<Self> {
        if source.kind == SourceKind::Project || source.root.join(".pkms.toml").is_file() {
            let project = crate::config::project::ProjectConfig::load(&source.root)?.rag;
            let path = source.rag_db.clone().map_or_else(
                || {
                    rag::project_index_path(
                        &source.root,
                        project
                            .index_dir
                            .as_deref()
                            .unwrap_or_else(|| Path::new(".data")),
                    )
                },
                Ok,
            )?;
            return Ok(Self {
                path,
                default_mode: project.mode.unwrap_or(RagRetrieveMode::Hybrid),
                project: Some(project),
            });
        }
        ensure!(
            source.kind == SourceKind::Org,
            "Project sources require the web feature"
        );
        let primary = source.is_personal
            || user
                .db_root
                .as_deref()
                .and_then(|path| path.canonicalize().ok())
                .is_some_and(|root| root == source.root);
        let path = source
            .rag_db
            .clone()
            .or_else(|| {
                if primary {
                    config.resolve_rag_db()
                } else {
                    None
                }
            })
            .unwrap_or_else(|| source.root.join(pkms_rag::DEFAULT_RAG_DB));
        Ok(Self {
            path,
            default_mode: RagRetrieveMode::Hybrid,
            project: None,
        })
    }

    fn embedding(
        &self,
        config: &ResolvedConfig,
        mode: RetrieveMode,
    ) -> Result<EmbeddingProviderConfig> {
        if mode == RetrieveMode::Bm25 {
            return Ok(EmbeddingProviderConfig::Hash);
        }
        if let Some(project) = &self.project {
            return rag::resolve_embedding_with_defaults(
                config,
                project.embedding_provider.as_deref(),
                project.embedding_model.as_deref(),
                project
                    .fastembed_model_dir
                    .as_ref()
                    .map(|path| config.resolved_db_root().join(path)),
            );
        }
        rag::resolve_embedding_provider_config(config)
    }
}

fn read_source<'a>(
    source: &'a WorkspaceSource,
    plan: &IndexPlan,
    config: &ResolvedConfig,
    catalog: &'a catalog::Catalog<'a>,
    request: &Request<'_>,
    default_limit: usize,
) -> Result<(IndexStatus<'a>, Vec<Hit<'a>>)> {
    let documents: Vec<_> = catalog
        .documents
        .iter()
        .filter(|doc| doc.source.name == source.name)
        .collect();
    let current: HashMap<_, _> = documents
        .iter()
        .filter_map(|&doc| {
            let relative = doc.path.strip_prefix(&source.root).ok()?.to_str()?;
            Some((relative, doc))
        })
        .collect();
    let mut status = IndexStatus {
        source: &source.name,
        db_path: plan.path.clone(),
        index_exists: plan.path.try_exists()?,
        last_indexed_at: None,
        mode: request.mode(plan.default_mode),
        indexed_notes: 0,
        missing_notes: current.len(),
        changed_notes: 0,
        outside_scope_notes: 0,
    };
    if !status.index_exists {
        let hits = lexical_fallback(source, request, status.mode, &documents, default_limit);
        return Ok((status, hits));
    }
    let snapshot = RagReadSnapshot::open(plan.path.clone())?;
    status.last_indexed_at = snapshot.status()?.last_indexed_at;
    let notes = documents.iter().filter_map(|doc| {
        let relative = doc.path.strip_prefix(&source.root).ok()?.to_str()?;
        Some(IndexedNote::from_document(
            relative,
            &doc.title,
            &doc.text,
            Some(&doc.org),
        ))
    });
    let freshness = snapshot.freshness(&source.root, notes)?;
    status.indexed_notes = freshness.current();
    status.missing_notes = freshness.missing;
    status.changed_notes = freshness.changed;
    status.outside_scope_notes = freshness.outside;

    let Some((query, limit, scope_args)) = request.terms(default_limit) else {
        return Ok((status, Vec::new()));
    };
    if status.indexed_notes == 0 || limit == 0 {
        return Ok((status, Vec::new()));
    }
    let scope = scope::for_root(scope_args, source.root.clone());
    let in_scope = |row: &SearchResult| {
        freshness.matches(row) && scope.matches(Path::new(&row.path), &row.tags, true)
    };
    let candidates = limit.saturating_mul(4);
    let passages = match request {
        Request::Search(_) => snapshot
            .search(query, candidates, &in_scope)?
            .into_iter()
            .map(|result| RetrieveResult {
                result,
                reason: "bm25".to_owned(),
            })
            .collect(),
        Request::Retrieve(_) => {
            let provider = pkms_rag::provider_from_config(&plan.embedding(config, status.mode)?)?;
            let request = RetrieveRequest {
                query: query.to_owned(),
                limit: candidates,
                mode: status.mode,
                max_token_budget: None,
                weights: pkms_rag::RetrieveWeights::default(),
            };
            snapshot.retrieve(&request, provider.as_ref(), &in_scope)?
        }
        Request::Status => unreachable!(),
    };
    let hits = passages
        .into_iter()
        .map(|mut passage| {
            let path = Path::new(&passage.result.path);
            let relative = path.strip_prefix(&source.root).unwrap_or(path);
            let doc = current[relative
                .to_str()
                .expect("Matched path came from the catalog")];
            let reference = passage_reference(doc, catalog, &passage.result);
            passage.result.path = doc.path.to_string_lossy().into_owned();
            Hit {
                reference,
                source: &source.name,
                line: passage.result.start_line,
                mode: status.mode,
                pdf: pdf_location(catalog, doc, &passage.result),
                passage,
            }
        })
        .collect();
    Ok((status, hits))
}

fn lexical_fallback<'a>(
    source: &'a WorkspaceSource,
    request: &Request<'_>,
    mode: RetrieveMode,
    documents: &[&'a Document<'a>],
    default_limit: usize,
) -> Vec<Hit<'a>> {
    let Some((query, limit, scope_args)) = request.terms(default_limit) else {
        return Vec::new();
    };
    if mode == RetrieveMode::Dense || query.trim().is_empty() {
        return Vec::new();
    }
    let query = query.to_lowercase();
    let scope = scope::for_root(scope_args, source.root.clone());
    documents
        .iter()
        .filter_map(|doc| {
            if !scope.matches(&doc.path, &doc.org.filetags, true) {
                return None;
            }
            let (index, text) = doc
                .text
                .lines()
                .enumerate()
                .find(|(_, line)| line.to_lowercase().contains(&query))
                .or_else(|| {
                    doc.title
                        .to_lowercase()
                        .contains(&query)
                        .then_some((0, doc.title.as_str()))
                })?;
            let line = u32::try_from(index + 1).ok()?;
            let destination = doc.destination(1, None);
            let relative = doc.path.strip_prefix(&source.root).ok()?.to_str()?;
            let uuid = destination
                .uuid
                .map_or_else(|| pkms_rag::project_note_id(relative), str::to_owned);
            Some(Hit {
                reference: destination.reference,
                source: &source.name,
                line,
                mode,
                pdf: None,
                passage: RetrieveResult {
                    reason: "lexical-fallback".to_owned(),
                    result: SearchResult {
                        chunk_id: format!("{uuid}:{line}"),
                        uuid,
                        title: doc.title.clone(),
                        path: doc.path.to_string_lossy().into_owned(),
                        aliases: doc.org.aliases.clone(),
                        tags: doc.org.filetags.clone(),
                        heading_path: Vec::new(),
                        heading_level: 0,
                        start_line: line,
                        end_line: line,
                        text: text.to_owned(),
                        scores: pkms_rag::ScoreBreakdown::default(),
                    },
                },
            })
        })
        .take(limit.saturating_mul(4))
        .collect()
}

fn passage_reference(
    doc: &Document<'_>,
    catalog: &catalog::Catalog<'_>,
    result: &SearchResult,
) -> String {
    if result.heading_level > 0
        && let Some(heading) = catalog::headings(doc, catalog)
            .into_iter()
            .rfind(|heading| heading.line_number <= result.start_line as usize)
    {
        return catalog::section_destination(doc, &heading).reference;
    }
    doc.destination(1, None).reference
}

fn pdf_location<'a>(
    catalog: &'a catalog::Catalog<'a>,
    doc: &Document<'_>,
    result: &SearchResult,
) -> Option<PdfLocation<'a>> {
    let project = catalog.projects.get(doc.source.name.as_str())?;
    let relative = doc.path.strip_prefix(&doc.source.root).ok()?.to_str()?;
    let (path, page) = result
        .heading_path
        .iter()
        .rev()
        .find_map(|heading| project.pdf_marker_location(relative, heading))?;
    doc.source
        .includes(path)
        .then_some(PdfLocation { path, page })
}

fn print_diagnostics(statuses: &[IndexStatus<'_>]) {
    for status in statuses {
        if !status.index_exists {
            eprintln!(
                "Source '{}': no index at {}. Run indexing in that source.",
                status.source,
                status.db_path.display()
            );
        } else if status.changed_notes + status.missing_notes > 0 {
            eprintln!(
                "Source '{}': {} changed and {} missing notes. Refresh that source's index.",
                status.source, status.changed_notes, status.missing_notes
            );
        }
    }
}

fn print_status(output: &OutputContext, statuses: &[IndexStatus<'_>]) -> Result<()> {
    if output.is_ndjson() {
        output.print_ndjson(statuses)
    } else if output.is_structured() {
        output.print_json(&serde_json::json!({ "sources": statuses }))
    } else {
        for status in statuses {
            println!(
                "{}  {}  {} current, {} changed, {} missing",
                status.source,
                status.db_path.display(),
                status.indexed_notes,
                status.changed_notes,
                status.missing_notes
            );
        }
        print_diagnostics(statuses);
        Ok(())
    }
}
