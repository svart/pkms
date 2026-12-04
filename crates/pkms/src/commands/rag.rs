#[cfg(feature = "web")]
use std::sync::Arc;
use std::{
    cell::RefCell,
    io::Write,
    path::{Path, PathBuf},
};

use anyhow::{Context, Result, bail, ensure};

#[cfg(feature = "web")]
use crate::editor;
use crate::{
    cli::{
        RagCommand, RagIndexArgs, RagIngestArgs, RagRetrieveArgs, RagRetrieveMode, RagSearchArgs,
        RagServeArgs, RagStatusArgs,
    },
    command_context::CommandContext,
    config::{
        ResolvedConfig,
        project::{ProjectConfig, ProjectRagConfig},
    },
    output::OutputContext,
};

const RAG_DB_ENV: &str = "PKMS_RAG_DB";
const RAG_EMBEDDING_DEVICE_ENV: &str = "PKMS_RAG_EMBEDDING_DEVICE";
const RAG_OPENVINO_PLUGIN_ENV: &str = "PKMS_RAG_OPENVINO_PLUGIN";
const RAG_EMBEDDING_PROVIDER_ENV: &str = "PKMS_RAG_EMBEDDING_PROVIDER";
const RAG_EMBEDDING_MODEL_ENV: &str = "PKMS_RAG_EMBEDDING_MODEL";
const RAG_FASTEMBED_MODEL_DIR_ENV: &str = "PKMS_RAG_FASTEMBED_MODEL_DIR";
const DEFAULT_RAG_HOST: &str = "127.0.0.1";
const DEFAULT_RAG_PORT: u16 = 7337;

pub fn run(command_ctx: &CommandContext<'_>, command: &RagCommand) -> Result<()> {
    match command {
        RagCommand::Status(args) => run_status(command_ctx, args),
        RagCommand::Ingest(args) => run_ingest(command_ctx, args),
        RagCommand::Index(args) => run_index(command_ctx, args),
        RagCommand::Search(args) => run_search(command_ctx, args),
        RagCommand::Retrieve(args) => run_retrieve(command_ctx, args),
        RagCommand::Serve(args) => run_serve(command_ctx, args),
    }
}

fn run_status(command_ctx: &CommandContext<'_>, args: &RagStatusArgs) -> Result<()> {
    let config = command_ctx.config();
    let root = config.resolved_db_root();
    let local = ProjectConfig::load(root)?;
    let db_path = scoped_index_path(args.rag_db.as_ref(), config, &local.rag)?;
    let ignore = local
        .ignore_patterns
        .unwrap_or_else(|| config.resolve_ignore_patterns());
    let status = pkms_rag::RagReadSnapshot::project_status(&db_path, Some((root, &ignore)))?;
    render_status(command_ctx.output(), &status)
}

fn run_ingest(command_ctx: &CommandContext<'_>, args: &RagIngestArgs) -> Result<()> {
    let config = command_ctx.config();
    let local = ProjectConfig::load(config.resolved_db_root())?;
    let db_path = scoped_index_path(args.rag_db.as_ref(), config, &local.rag)?;
    let records = pkms_rag::load_ndjson(&args.path)?;
    let provider_config = project_embedding(config, &local.rag)?;
    let provider = pkms_rag::provider_from_config(&provider_config)?;
    let summary = pkms_rag::RagIndex::open(db_path)?.ingest(&records, provider.as_ref(), false)?;
    render_ingest_summary(command_ctx.output(), &summary)
}

fn run_index(command_ctx: &CommandContext<'_>, args: &RagIndexArgs) -> Result<()> {
    if args.output_format.is_some() || command_ctx.output().is_structured() {
        bail!("--output-format is not supported by pkms rag index");
    }
    let config = command_ctx.config();
    let root = config.resolved_db_root();
    let local = ProjectConfig::load(root)?;
    let path = scoped_index_path(args.rag_db.as_ref(), config, &local.rag)?;
    let progress = if root.join(".pkms.toml").is_file() {
        index_project(command_ctx, &local.rag, path, Some(args))?
    } else {
        let provider = resolve_index_embedding_provider_config(config, args)?;
        build_index(
            root,
            path,
            config.resolve_ignore_patterns(),
            &provider,
            Some(args),
        )?
    };
    render_index_progress(command_ctx.output(), &progress)
}

pub(super) fn index_project(
    context: &CommandContext<'_>,
    settings: &ProjectRagConfig,
    path: PathBuf,
    args: Option<&RagIndexArgs>,
) -> Result<pkms_rag::IndexProgress> {
    let config = context.config();
    let root = config.resolved_db_root();
    let mut provider = resolve_embedding_with_defaults(
        config,
        settings.embedding_provider.as_deref(),
        settings.embedding_model.as_deref(),
        settings
            .fastembed_model_dir
            .as_ref()
            .map(|directory| root.join(directory)),
    )?;
    apply_embedding_batch_size(
        &mut provider,
        args.and_then(|args| args.embedding_batch_size),
    );
    let ignore = ProjectConfig::load(root)?
        .ignore_patterns
        .unwrap_or_else(|| config.resolve_ignore_patterns());
    build_index(root, path, ignore, &provider, args)
}

fn build_index(
    root: &Path,
    path: PathBuf,
    ignore_patterns: Vec<String>,
    provider: &pkms_rag::EmbeddingProviderConfig,
    args: Option<&RagIndexArgs>,
) -> Result<pkms_rag::IndexProgress> {
    let indexer = pkms_rag::BackgroundIndexer::new(path, None, Some(root.to_path_buf()))
        .with_ignore_patterns(ignore_patterns)
        .with_embedding_max_body_chars(
            args.and_then(|args| args.embedding_max_body_chars)
                .unwrap_or(pkms_rag::DEFAULT_EMBEDDING_MAX_BODY_CHARS),
        )
        .with_force_rebuild(args.is_some_and(|args| args.force_rebuild));
    let progress_printer = RefCell::new(RagIndexProgressPrinter::default());
    indexer.run_sync_with_provider_config_and_progress(provider, |progress| {
        progress_printer.borrow_mut().render(progress);
    })
}

fn run_search(command_ctx: &CommandContext<'_>, args: &RagSearchArgs) -> Result<()> {
    let config = command_ctx.config();
    let local = ProjectConfig::load(config.resolved_db_root())?;
    let db_path = scoped_index_path(args.rag_db.as_ref(), config, &local.rag)?;
    let results = read_current(
        command_ctx,
        local,
        &db_path,
        &args.scope,
        |snapshot, matches| snapshot.search(&args.query, args.limit, matches),
    )?;
    let response = pkms_rag::SearchResponse {
        query: args.query.clone(),
        results,
    };
    render_search_response(command_ctx.output(), &response)
}

fn run_retrieve(command_ctx: &CommandContext<'_>, args: &RagRetrieveArgs) -> Result<()> {
    let config = command_ctx.config();
    let local = ProjectConfig::load(config.resolved_db_root())?;
    let db_path = scoped_index_path(args.rag_db.as_ref(), config, &local.rag)?;
    let mode = retrieve_mode(
        args.mode
            .or(local.rag.mode)
            .unwrap_or(RagRetrieveMode::Hybrid),
    );
    let provider_config = if mode == pkms_rag::RetrieveMode::Bm25 {
        pkms_rag::EmbeddingProviderConfig::Hash
    } else {
        project_embedding(config, &local.rag)?
    };
    let provider = pkms_rag::provider_from_config(&provider_config)?;
    let request = pkms_rag::RetrieveRequest {
        query: args.query.clone(),
        limit: args
            .limit
            .or(local.rag.limit.map(std::num::NonZeroUsize::get))
            .unwrap_or(10),
        mode,
        max_token_budget: args
            .max_token_budget
            .or(local.rag.max_token_budget.map(std::num::NonZeroUsize::get)),
        weights: pkms_rag::RetrieveWeights::default(),
    };
    let results = read_current(
        command_ctx,
        local,
        &db_path,
        &args.scope,
        |snapshot, matches| snapshot.retrieve(&request, provider.as_ref(), matches),
    )?;
    let response = pkms_rag::RetrieveResponse {
        query: request.query,
        mode,
        results,
    };
    render_retrieve_response(command_ctx.output(), &response)
}

fn read_current<T: Default>(
    context: &CommandContext<'_>,
    local: ProjectConfig,
    path: &Path,
    scope: &crate::cli::ScopeArgs,
    select: impl FnOnce(
        &pkms_rag::RagReadSnapshot,
        &dyn Fn(&pkms_rag::SearchResult) -> bool,
    ) -> Result<T>,
) -> Result<T> {
    let config = context.config();
    let scope = super::scope::filter_from_args(scope, config);
    let ignore = local
        .ignore_patterns
        .unwrap_or_else(|| config.resolve_ignore_patterns());
    pkms_rag::RagReadSnapshot::read(
        path,
        Some((config.resolved_db_root(), &ignore)),
        |snapshot, freshness| {
            select(snapshot, &|result| {
                freshness.is_none_or(|current| current.matches(result))
                    && scope.matches(Path::new(&result.path), &result.tags, true)
            })
        },
    )
}

fn run_serve(command_ctx: &CommandContext<'_>, args: &RagServeArgs) -> Result<()> {
    let config = command_ctx.config();
    let local = ProjectConfig::load(config.resolved_db_root())?;
    let (notes_root, index_source) = resolve_index_sources(
        args.notes_root.as_ref(),
        args.index_source.as_ref(),
        command_ctx.config(),
    );
    let options = pkms_rag::RagServeOptions {
        db_path: scoped_index_path(args.rag_db.as_ref(), config, &local.rag)?,
        ignore_patterns: notes_root
            .as_ref()
            .map(|root| ProjectConfig::load(root).map(|config| config.ignore_patterns))
            .transpose()?
            .flatten()
            .unwrap_or_else(|| config.resolve_ignore_patterns()),
        notes_root,
        index_source,
        embedding_provider_config: Some(project_embedding(config, &local.rag)?),
        host: args
            .host
            .clone()
            .unwrap_or_else(|| DEFAULT_RAG_HOST.to_string()),
        port: resolve_rag_port(args.port),
    };
    let output = command_ctx.output();
    #[cfg(feature = "web")]
    {
        let note_viewer = rag_note_viewer(command_ctx, options.notes_root.as_ref())?;
        pkms_rag::serve_with_note_viewer(options, note_viewer, |started| {
            render_serve_started(output, started)
        })
    }
    #[cfg(not(feature = "web"))]
    pkms_rag::serve(options, |started| render_serve_started(output, started))
}

fn render_serve_started(output: &OutputContext, started: &pkms_rag::RagServeStarted) -> Result<()> {
    if output.is_structured() {
        output.print_structured(started)?;
    } else {
        println!("Serving {}", started.url);
        println!("RAG database: {}", started.db_path);
    }
    std::io::stdout().flush()?;
    Ok(())
}

#[cfg(feature = "web")]
fn rag_note_viewer(
    command_ctx: &CommandContext<'_>,
    notes_root: Option<&PathBuf>,
) -> Result<Arc<dyn pkms_rag::NoteViewer>> {
    let mut config = command_ctx.config().web_command_config();
    if let Some(notes_root) = notes_root {
        config.org.db_root = notes_root.clone();
        config.org.home_dir = command_ctx.config().runtime_inputs().home_dir.clone();
    }
    let viewer = pkms_web::NoteViewer::new(config, editor::open_target, editor::DEFAULT_EDITOR)?;
    Ok(Arc::new(RagWebNoteViewer { viewer }))
}

#[cfg(feature = "web")]
struct RagWebNoteViewer {
    viewer: pkms_web::NoteViewer,
}

#[cfg(feature = "web")]
impl pkms_rag::NoteViewer for RagWebNoteViewer {
    fn respond(
        &self,
        request: pkms_rag::NoteViewerRequest,
    ) -> Result<pkms_rag::NoteViewerResponse> {
        let response = self.viewer.respond(pkms_web::ViewerRequest {
            method: web_viewer_method(request.method),
            path: request.path,
            query: request.query,
        })?;
        Ok(pkms_rag::NoteViewerResponse {
            status: response.status,
            content_type: response.content_type,
            body: response.body,
        })
    }
}

#[cfg(feature = "web")]
fn web_viewer_method(method: pkms_rag::NoteViewerMethod) -> pkms_web::ViewerMethod {
    match method {
        pkms_rag::NoteViewerMethod::Get => pkms_web::ViewerMethod::Get,
        pkms_rag::NoteViewerMethod::Head => pkms_web::ViewerMethod::Head,
        pkms_rag::NoteViewerMethod::Post => pkms_web::ViewerMethod::Post,
    }
}

fn render_status(ctx: &OutputContext, status: &pkms_rag::StatusResponse) -> Result<()> {
    if ctx.is_structured() {
        return ctx.print_structured(status);
    }
    println!("RAG database: {}", status.db_path);
    if !status.index_exists {
        println!("Index is missing. Run `pkms rag index` to build it.");
    }
    println!("Schema version: {}", status.schema_version);
    println!("Notes: {}", status.notes);
    println!("Chunks: {}", status.chunks);
    println!("Links: {}", status.links);
    println!("Stale chunks: {}", status.stale_chunks);
    println!("FTS rows: {}", status.fts_rows);
    println!("Embeddings: {}", status.embeddings);
    match status.last_indexed_at {
        Some(timestamp) => {
            let indexed_at = chrono::DateTime::from_timestamp(timestamp, 0).map_or_else(
                || timestamp.to_string(),
                |date| date.format("%F %T UTC").to_string(),
            );
            println!("Last indexed at: {indexed_at}");
        }
        None => println!("Last indexed at: never"),
    }
    if !status.embedding_models.is_empty() {
        println!("Embedding models: {}", status.embedding_models.join(", "));
    }
    if let Some(source) = &status.source {
        println!("Source root: {}", source.root);
        println!("Source files: {} discovered", source.discovered_files);
        println!(
            "Source notes: {} indexable, {} indexed, {} empty, {} excluded, {} missing, {} changed",
            source.indexable_notes,
            source.indexed_notes,
            source.empty_notes,
            source.excluded_files,
            source.missing_notes,
            source.changed_notes
        );
        println!("Orphaned index notes: {}", source.orphaned_index_notes);
        if source.missing_notes + source.changed_notes > 0 {
            println!("Index is behind the source; run `pkms rag index` to refresh it.");
        }
    }
    Ok(())
}

pub(super) fn render_ingest_summary(
    ctx: &OutputContext,
    summary: &pkms_rag::IngestSummary,
) -> Result<()> {
    if ctx.is_structured() {
        return ctx.print_structured(summary);
    }
    println!(
        "Ingested {} notes, {} chunks, {} links",
        summary.notes_seen, summary.chunks_seen, summary.links_seen
    );
    println!(
        "Upserted {} notes, {} chunks; computed {} embeddings",
        summary.notes_upserted, summary.chunks_upserted, summary.embeddings_computed
    );
    if summary.notes_deleted > 0 || summary.chunks_deleted > 0 {
        println!(
            "Deleted {} notes, {} chunks",
            summary.notes_deleted, summary.chunks_deleted
        );
    }
    Ok(())
}

pub(super) fn render_index_progress(
    ctx: &OutputContext,
    progress: &pkms_rag::IndexProgress,
) -> Result<()> {
    if ctx.is_structured() {
        return ctx.print_structured(progress);
    }
    println!("Index phase: {}", progress.phase);
    println!("Step: {}", progress.current_step);
    if !progress.message.is_empty() {
        println!("{}", progress.message);
    }
    println!(
        "Processed records: {}/{}",
        progress.processed_records, progress.total_records
    );
    println!(
        "Notes: {} seen, {} upserted, {} deleted",
        progress.notes_seen, progress.notes_upserted, progress.notes_deleted
    );
    println!(
        "Chunks: {} seen, {} upserted, {} unchanged, {} deleted",
        progress.chunks_seen,
        progress.chunks_upserted,
        progress.chunks_unchanged,
        progress.chunks_deleted
    );
    println!(
        "Embeddings: {} computed, {} skipped",
        progress.embeddings_computed, progress.embeddings_skipped
    );
    Ok(())
}

#[derive(Default)]
struct RagIndexProgressPrinter {
    last_step: Option<pkms_rag::IndexStep>,
    last_bucket: Option<u64>,
}

impl RagIndexProgressPrinter {
    fn render(&mut self, progress: &pkms_rag::IndexProgress) {
        let bucket = progress_bucket(progress);
        let step_changed = self.last_step != Some(progress.current_step);
        let bucket_changed = self.last_bucket != bucket;
        let terminal = matches!(
            progress.phase,
            pkms_rag::IndexPhase::Complete
                | pkms_rag::IndexPhase::Error
                | pkms_rag::IndexPhase::Idle
        );
        if !step_changed && !bucket_changed && !terminal {
            return;
        }
        eprintln!("{}", format_index_progress_line(progress));
        self.last_step = Some(progress.current_step);
        self.last_bucket = bucket;
    }
}

fn progress_bucket(progress: &pkms_rag::IndexProgress) -> Option<u64> {
    if progress.current_step == pkms_rag::IndexStep::EmbedChunks && progress.total_embeddings > 0 {
        return progress
            .processed_embeddings
            .saturating_mul(20)
            .checked_div(progress.total_embeddings);
    }
    progress
        .processed_records
        .saturating_mul(20)
        .checked_div(progress.total_records)
}

fn format_index_progress_line(progress: &pkms_rag::IndexProgress) -> String {
    match progress.current_step {
        pkms_rag::IndexStep::IngestRecords if progress.total_records == 0 => {
            "RAG index: Processing records: none found.".to_string()
        }
        pkms_rag::IndexStep::IngestRecords => format!(
            "RAG index: Processing records {}/{} ({})",
            progress.processed_records,
            progress.total_records,
            percent(progress.processed_records, progress.total_records)
        ),
        pkms_rag::IndexStep::EmbedChunks if progress.total_embeddings == 0 => {
            "RAG index: Embedding chunks: none needed.".to_string()
        }
        pkms_rag::IndexStep::EmbedChunks => {
            format!(
                "RAG index: Embedding chunks {}/{} ({})",
                progress.processed_embeddings,
                progress.total_embeddings,
                percent(progress.processed_embeddings, progress.total_embeddings)
            )
        }
        pkms_rag::IndexStep::CleanupStale => "RAG index: Removing stale index rows.".to_string(),
        pkms_rag::IndexStep::Complete => format!(
            "RAG index: Complete ({} records, {} chunks, {} embeddings computed).",
            progress.processed_records, progress.chunks_seen, progress.embeddings_computed
        ),
        pkms_rag::IndexStep::Error => format!("RAG index: Error: {}", progress.message),
        _ if !progress.message.is_empty() => format!("RAG index: {}", progress.message),
        _ => format!("RAG index: {}", progress.current_step),
    }
}

fn percent(processed: u64, total: u64) -> String {
    let percent = processed
        .saturating_mul(100)
        .checked_div(total)
        .unwrap_or(0);
    format!("{percent}%")
}

fn render_search_response(ctx: &OutputContext, response: &pkms_rag::SearchResponse) -> Result<()> {
    if ctx.is_ndjson() {
        return ctx.print_ndjson(&response.results);
    }
    if ctx.is_json() {
        return ctx.print_json(response);
    }
    if response.results.is_empty() {
        println!("No RAG search results for '{}'.", response.query);
        return Ok(());
    }
    for result in &response.results {
        println!(
            "{} [{}:{}-{}] score {:.4}",
            result.title,
            result.path,
            result.start_line,
            result.end_line,
            result.scores.final_score
        );
        if !result.heading_path.is_empty() {
            println!("  {}", result.heading_path.join(" / "));
        }
        println!("  {}", text_snippet(&result.text, 220));
    }
    Ok(())
}

pub(super) fn render_retrieve_response(
    ctx: &OutputContext,
    response: &pkms_rag::RetrieveResponse,
) -> Result<()> {
    if ctx.is_ndjson() {
        return ctx.print_ndjson(&response.results);
    }
    if ctx.is_json() {
        return ctx.print_json(response);
    }
    if response.results.is_empty() {
        println!("No RAG retrieval results for '{}'.", response.query);
        return Ok(());
    }
    for (index, result) in response.results.iter().enumerate() {
        if index > 0 {
            println!();
        }
        let item = &result.result;
        println!(
            "[{}:{}-{}] score {:.3} ({})",
            item.path, item.start_line, item.end_line, item.scores.final_score, result.reason
        );
        println!("{}", item.title);
        println!("{}", text_snippet(&item.text, 220));
    }
    Ok(())
}

pub(super) fn retrieve_mode(mode: RagRetrieveMode) -> pkms_rag::RetrieveMode {
    match mode {
        RagRetrieveMode::Hybrid => pkms_rag::RetrieveMode::Hybrid,
        RagRetrieveMode::Bm25 => pkms_rag::RetrieveMode::Bm25,
        RagRetrieveMode::Dense => pkms_rag::RetrieveMode::Dense,
    }
}

pub(super) fn resolve_rag_db(rag_db: Option<&PathBuf>, config: &ResolvedConfig) -> PathBuf {
    rag_db
        .cloned()
        .or_else(|| runtime_path(config, RAG_DB_ENV))
        .or_else(|| config.resolve_rag_db())
        .unwrap_or_else(|| PathBuf::from(pkms_rag::DEFAULT_RAG_DB))
}

fn resolve_index_sources(
    notes_root_arg: Option<&PathBuf>,
    index_source_arg: Option<&PathBuf>,
    config: &ResolvedConfig,
) -> (Option<PathBuf>, Option<PathBuf>) {
    let notes_root = notes_root_arg.cloned();
    let index_source = index_source_arg.cloned();
    if notes_root.is_some() || index_source.is_some() {
        (notes_root, index_source)
    } else {
        (Some(config.resolved_db_root().to_path_buf()), None)
    }
}

pub(super) fn resolve_embedding_provider_config(
    config: &ResolvedConfig,
) -> Result<pkms_rag::EmbeddingProviderConfig> {
    resolve_embedding_with_defaults(
        config,
        None,
        config.rag_embedding_model(),
        config.resolve_rag_fastembed_model_dir(),
    )
}

pub(super) fn resolve_embedding_with_defaults(
    config: &ResolvedConfig,
    provider: Option<&str>,
    model: Option<&str>,
    model_dir: Option<PathBuf>,
) -> Result<pkms_rag::EmbeddingProviderConfig> {
    let runtime = config.runtime_inputs();
    let provider = runtime
        .non_empty_var(RAG_EMBEDDING_PROVIDER_ENV)
        .or(provider);
    let model = runtime.non_empty_var(RAG_EMBEDDING_MODEL_ENV).or(model);
    let model_dir = runtime_path(config, RAG_FASTEMBED_MODEL_DIR_ENV).or(model_dir);
    let mut provider = pkms_rag::embedding_provider_config(provider, model, model_dir.as_deref())
        .context("failed to read RAG embedding provider configuration")?;
    if let pkms_rag::EmbeddingProviderConfig::FastEmbed { execution, .. } = &mut provider {
        if let Some(device) = runtime
            .non_empty_var(RAG_EMBEDDING_DEVICE_ENV)
            .or_else(|| config.rag_embedding_device())
        {
            execution.device = device.parse()?;
        }
        if execution.device != pkms_rag::EmbeddingDevice::Cpu {
            execution.openvino_plugin = resolve_openvino_plugin(config);
        }
    }
    Ok(provider)
}

fn resolve_openvino_plugin(config: &ResolvedConfig) -> Option<PathBuf> {
    runtime_path(config, RAG_OPENVINO_PLUGIN_ENV).or_else(|| {
        let paths = config.runtime_inputs().var_os("LD_LIBRARY_PATH")?;
        std::env::split_paths(paths)
            .filter(|dir| dir.is_absolute())
            .map(|dir| dir.join(pkms_rag::OPENVINO_LINUX_PLUGIN))
            .find(|path| path.is_file())
    })
}

fn resolve_index_embedding_provider_config(
    config: &ResolvedConfig,
    args: &RagIndexArgs,
) -> Result<pkms_rag::EmbeddingProviderConfig> {
    let mut provider_config = resolve_embedding_provider_config(config)?;
    apply_embedding_batch_size(&mut provider_config, args.embedding_batch_size);
    Ok(provider_config)
}

pub(super) fn apply_embedding_batch_size(
    provider: &mut pkms_rag::EmbeddingProviderConfig,
    requested: Option<usize>,
) {
    if let Some(embedding_batch_size) = requested
        && let pkms_rag::EmbeddingProviderConfig::FastEmbed { batch_size, .. } = provider
    {
        *batch_size = embedding_batch_size;
    }
}

fn runtime_path(config: &ResolvedConfig, key: &str) -> Option<PathBuf> {
    config
        .runtime_inputs()
        .non_empty_var(key)
        .map(PathBuf::from)
}

fn resolve_rag_port(port: Option<u16>) -> u16 {
    port.unwrap_or(DEFAULT_RAG_PORT)
}

fn text_snippet(text: &str, max_chars: usize) -> String {
    let mut snippet = text.chars().take(max_chars).collect::<String>();
    if text.chars().count() > max_chars {
        snippet.push_str("...");
    }
    snippet.replace('\n', " ")
}

fn scoped_index_path(
    explicit: Option<&PathBuf>,
    config: &ResolvedConfig,
    local: &ProjectRagConfig,
) -> Result<PathBuf> {
    let root = config.resolved_db_root();
    if explicit.is_none() && root.join(".pkms.toml").is_file() {
        return project_index_path(
            root,
            local
                .index_dir
                .as_deref()
                .unwrap_or_else(|| Path::new(".data")),
        );
    }
    Ok(resolve_rag_db(explicit, config))
}

fn project_embedding(
    config: &ResolvedConfig,
    local: &ProjectRagConfig,
) -> Result<pkms_rag::EmbeddingProviderConfig> {
    resolve_embedding_with_defaults(
        config,
        local.embedding_provider.as_deref(),
        local
            .embedding_model
            .as_deref()
            .or_else(|| config.rag_embedding_model()),
        local
            .fastembed_model_dir
            .as_ref()
            .map(|path| config.resolved_db_root().join(path))
            .or_else(|| config.resolve_rag_fastembed_model_dir()),
    )
}

pub(super) fn project_index_path(root: &Path, relative_directory: &Path) -> Result<PathBuf> {
    use std::path::Component;

    ensure!(
        !relative_directory.as_os_str().is_empty()
            && relative_directory
                .components()
                .all(|part| matches!(part, Component::Normal(_) | Component::CurDir)),
        "Project RAG index_dir must be a relative directory within the project"
    );
    let mut directory = root.to_path_buf();
    for component in relative_directory.components() {
        directory.push(component);
        reject_symlink(&directory)?;
    }
    let index = directory.join("pkms-rag.sqlite3");
    for suffix in ["", "-wal", "-shm", "-journal", ".lock"] {
        reject_symlink(&directory.join(format!("pkms-rag.sqlite3{suffix}")))?;
    }
    Ok(index)
}

fn reject_symlink(path: &Path) -> Result<()> {
    match path.symlink_metadata() {
        Ok(metadata) => ensure!(
            !metadata.is_symlink(),
            "Project index path cannot be a symbolic link: {}",
            path.display()
        ),
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
        Err(error) => {
            return Err(error).with_context(|| format!("Cannot inspect {}", path.display()));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::RagConfig;
    use std::path::PathBuf;

    #[test]
    fn resolve_embedding_provider_config_uses_configured_fastembed_model_dir() {
        let mut config = ResolvedConfig::for_test_db("/db");
        config.rag = Some(RagConfig {
            embedding_device: Some("cpu".to_string()),
            rag_db: None,
            embedding_model: None,
            fastembed_model_dir: Some(PathBuf::from("models/bge-small")),
        });

        let provider_config = resolve_embedding_provider_config(&config).expect("config resolves");

        assert_eq!(
            provider_config,
            pkms_rag::EmbeddingProviderConfig::FastEmbed {
                model_name: pkms_rag::DEFAULT_FASTEMBED_MODEL.to_string(),
                batch_size: pkms_rag::DEFAULT_FASTEMBED_BATCH_SIZE,
                model_dir: Some(PathBuf::from("/db/models/bge-small")),
                execution: pkms_rag::EmbeddingExecution {
                    device: pkms_rag::EmbeddingDevice::Cpu,
                    openvino_plugin: None,
                },
            }
        );
    }

    #[test]
    fn resolve_embedding_provider_config_prefers_env_values_over_config() {
        let mut config = ResolvedConfig::for_test_db("/db");
        config.runtime = crate::environment::RuntimeInputs::from_values(&[
            (RAG_EMBEDDING_PROVIDER_ENV, "fastembed"),
            (RAG_EMBEDDING_DEVICE_ENV, "gpu"),
            (RAG_EMBEDDING_MODEL_ENV, "Xenova/all-MiniLM-L12-v2"),
            (RAG_FASTEMBED_MODEL_DIR_ENV, "/env/pkms/models"),
            (RAG_OPENVINO_PLUGIN_ENV, "/env/pkms/openvino.so"),
        ]);
        config.rag = Some(RagConfig {
            embedding_device: Some("cpu".to_string()),
            rag_db: None,
            embedding_model: Some("Xenova/bge-small-en-v1.5".to_string()),
            fastembed_model_dir: Some(PathBuf::from("config/pkms/models")),
        });

        let provider_config = resolve_embedding_provider_config(&config).expect("config resolves");

        assert_eq!(
            provider_config,
            pkms_rag::EmbeddingProviderConfig::FastEmbed {
                model_name: "Xenova/all-MiniLM-L12-v2".to_string(),
                batch_size: pkms_rag::DEFAULT_FASTEMBED_BATCH_SIZE,
                model_dir: Some(PathBuf::from("/env/pkms/models")),
                execution: pkms_rag::EmbeddingExecution {
                    device: pkms_rag::EmbeddingDevice::Gpu,
                    openvino_plugin: Some(PathBuf::from("/env/pkms/openvino.so")),
                },
            }
        );
    }

    #[test]
    fn resolve_embedding_provider_config_selects_hash_from_env() {
        let mut config = ResolvedConfig::for_test_db("/db");
        config.runtime =
            crate::environment::RuntimeInputs::from_values(&[(RAG_EMBEDDING_PROVIDER_ENV, "hash")]);

        let provider_config = resolve_embedding_provider_config(&config).expect("config resolves");

        assert_eq!(provider_config, pkms_rag::EmbeddingProviderConfig::Hash);
    }

    #[test]
    fn resolve_openvino_plugin_searches_absolute_library_paths() {
        let directory = tempfile::tempdir().unwrap();
        let plugin = directory.path().join(pkms_rag::OPENVINO_LINUX_PLUGIN);
        std::fs::write(&plugin, []).unwrap();
        let paths = std::env::join_paths([std::path::Path::new("."), directory.path()]).unwrap();
        let mut config = ResolvedConfig::for_test_db("/db");
        config.runtime = crate::environment::RuntimeInputs::from_values(&[(
            "LD_LIBRARY_PATH",
            paths.to_str().unwrap(),
        )]);
        assert_eq!(resolve_openvino_plugin(&config), Some(plugin));
    }

    #[test]
    fn resolve_embedding_provider_config_rejects_unknown_env_provider() {
        let mut config = ResolvedConfig::for_test_db("/db");
        config.runtime = crate::environment::RuntimeInputs::from_values(&[(
            RAG_EMBEDDING_PROVIDER_ENV,
            "unknown",
        )]);

        let err = resolve_embedding_provider_config(&config).expect_err("provider is rejected");

        assert!(format!("{err:#}").contains("unsupported embedding provider"));
    }

    #[test]
    fn resolve_rag_db_prefers_cli_then_active_env_then_config() {
        let mut config = ResolvedConfig::for_test_db("/db");
        config.runtime =
            crate::environment::RuntimeInputs::from_values(&[("PKMS_RAG_DB", "/env/rag.sqlite3")]);
        config.rag = Some(RagConfig {
            embedding_device: None,
            rag_db: Some(PathBuf::from("config/rag.sqlite3")),
            embedding_model: None,
            fastembed_model_dir: None,
        });

        let cli_rag_db = PathBuf::from("/cli/rag.sqlite3");

        assert_eq!(resolve_rag_db(Some(&cli_rag_db), &config), cli_rag_db);
        assert_eq!(
            resolve_rag_db(None, &config),
            PathBuf::from("/env/rag.sqlite3")
        );
        config.runtime = crate::environment::RuntimeInputs::default();
        assert_eq!(
            resolve_rag_db(None, &config),
            PathBuf::from("/db/config/rag.sqlite3")
        );
    }

    #[test]
    fn resolve_index_embedding_provider_config_applies_cli_batch_size() {
        let config = ResolvedConfig::for_test_db("/db");
        let args = RagIndexArgs {
            rag_db: None,
            force_rebuild: false,
            embedding_batch_size: Some(8),
            embedding_max_body_chars: None,
            output_format: None,
        };

        let provider_config =
            resolve_index_embedding_provider_config(&config, &args).expect("config resolves");

        assert_eq!(
            provider_config,
            pkms_rag::EmbeddingProviderConfig::FastEmbed {
                model_name: pkms_rag::DEFAULT_FASTEMBED_MODEL.to_string(),
                batch_size: 8,
                model_dir: None,
                execution: pkms_rag::EmbeddingExecution::default(),
            }
        );
    }
}
