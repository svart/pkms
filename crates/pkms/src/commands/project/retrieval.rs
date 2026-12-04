use crate::cli::{ProjectCommand, RagIndexArgs, RagRetrieveMode};
use crate::command_context::CommandContext;
use crate::commands::rag;
use crate::config::project::ProjectConfig;
use anyhow::{Result, ensure};
use pkms_org::{DailyNoteScope, ScopeFilter};
use pkms_rag::{
    EmbeddingProviderConfig, RagIndex, RetrieveMode, RetrieveRequest, RetrieveWeights,
    provider_from_config,
};
use pkms_web::Project;
use std::num::NonZeroUsize;
use std::path::Path;

pub(in crate::commands) fn run(
    context: &CommandContext<'_>,
    command: &ProjectCommand,
    index_args: Option<&RagIndexArgs>,
) -> Result<()> {
    let output = context.output();
    let root = context.config().resolved_db_root();
    ensure!(
        root.is_dir(),
        "Project root is not a directory: {}",
        root.display()
    );
    let config = ProjectConfig::load(root)?.rag;
    let path = rag::project_index_path(
        root,
        config
            .index_dir
            .as_deref()
            .unwrap_or_else(|| Path::new(".data")),
    )?;
    let embedding_config = || {
        rag::resolve_embedding_with_defaults(
            context.config(),
            config.embedding_provider.as_deref(),
            config.embedding_model.as_deref(),
            config
                .fastembed_model_dir
                .as_ref()
                .map(|directory| root.join(directory)),
        )
    };
    if let ProjectCommand::Retrieve {
        query,
        path_prefix,
        limit,
        mode,
        max_token_budget,
    } = command
    {
        ensure!(
            path.is_file(),
            "No project index at {}. Run `pkms project --path {} index` first.",
            path.display(),
            root.display()
        );
        let index = RagIndex::open(path)?;
        let mode = rag::retrieve_mode(mode.or(config.mode).unwrap_or(RagRetrieveMode::Hybrid));
        let provider_config = if mode == RetrieveMode::Bm25 {
            EmbeddingProviderConfig::Hash
        } else {
            embedding_config()?
        };
        let request = RetrieveRequest {
            query: query.clone(),
            limit: limit.or(config.limit.map(NonZeroUsize::get)).unwrap_or(10),
            max_token_budget: Some(
                max_token_budget
                    .or(config.max_token_budget.map(NonZeroUsize::get))
                    .unwrap_or(4000),
            ),
            mode,
            weights: RetrieveWeights::default(),
        };
        let scope = ScopeFilter {
            db_root: root.to_owned(),
            include_tags: Vec::new(),
            exclude_tags: Vec::new(),
            path_prefix: path_prefix.clone(),
            daily_notes: DailyNoteScope::Include,
            modified_since: None,
        };
        let provider = provider_from_config(&provider_config)?;
        let response = index.retrieve_scoped(&request, provider.as_ref(), &scope)?;
        return rag::render_retrieve_response(output, &response);
    }

    match command {
        ProjectCommand::Index => {
            let progress = rag::index_project(context, &config, path, index_args)?;
            if output.is_structured() {
                output.print_structured(&progress)
            } else {
                rag::render_index_progress(output, &progress)
            }
        }
        ProjectCommand::Status => {
            if !path.is_file() {
                let documents = Project::scan(root)?.corpus().count();
                if output.is_structured() {
                    output.print_structured(&serde_json::json!({
                        "db_path": path,
                        "index_exists": false,
                        "source": {"root": root, "indexable_notes": documents, "missing_notes": documents, "changed_notes": 0, "orphaned_index_notes": 0},
                    }))?;
                } else {
                    println!(
                        "No project index at {}. Run `pkms project index` from the project root.",
                        path.display()
                    );
                }
                return Ok(());
            }
            let status = RagIndex::open(path)?.status_with_source(root, &[])?;
            if output.is_structured() {
                output.print_structured(&status)
            } else if let Some(source) = status.source {
                println!("Project index: {}", status.db_path);
                println!(
                    "{} indexed documents, {} chunks, {} missing, {} changed, {} orphaned.",
                    source.indexed_notes,
                    status.chunks,
                    source.missing_notes,
                    source.changed_notes,
                    source.orphaned_index_notes
                );
                if source.missing_notes + source.changed_notes + source.orphaned_index_notes > 0 {
                    println!("Run `pkms project index` from the project root to refresh.");
                }
                Ok(())
            } else {
                Ok(())
            }
        }
        _ => unreachable!(),
    }
}
