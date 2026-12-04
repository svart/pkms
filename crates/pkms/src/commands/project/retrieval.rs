use crate::cli::{ProjectCommand, RagIndexArgs, RagRetrieveMode};
use crate::command_context::CommandContext;
use crate::commands::rag;
use crate::config::project::ProjectConfig;
use anyhow::{Context, Result, ensure};
use pkms_org::{DailyNoteScope, ScopeFilter};
use pkms_rag::{
    EmbeddingProviderConfig, ProjectDocumentInput, ProjectHeadingInput, ProjectSource, RagIndex,
    RetrieveMode, RetrieveRequest, RetrieveWeights, provider_from_config,
};
use pkms_web::Project;
use std::num::NonZeroUsize;
use std::path::{Path, PathBuf};

const INDEX_NAME: &str = "pkms-project-rag.sqlite3";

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
    let path = index_path(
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

    let project = Project::scan(root)?;
    let source = ProjectSource {
        root: project.root(),
        documents: project
            .corpus()
            .map(|doc| ProjectDocumentInput {
                path: doc.path,
                title: doc.title,
                text: doc.text,
                headings: doc
                    .headings
                    .into_iter()
                    .map(|heading| ProjectHeadingInput {
                        title: heading.title,
                        level: heading.level,
                        line: heading.line,
                    })
                    .collect(),
            })
            .collect(),
    };
    match command {
        ProjectCommand::Index => {
            let mut provider_config = embedding_config()?;
            if let Some(args) = index_args {
                rag::apply_embedding_batch_size(&mut provider_config, args.embedding_batch_size);
                eprintln!("Indexing project {} at {}", root.display(), path.display());
            }
            let provider = provider_from_config(&provider_config)?;
            if index_args.is_some_and(|args| args.force_rebuild) {
                RagIndex::remove_files(&path)?;
            }
            let index = RagIndex::open(path)?;
            let summary = source.index_with_embedding_max_body_chars(
                &index,
                provider.as_ref(),
                index_args
                    .and_then(|args| args.embedding_max_body_chars)
                    .unwrap_or(pkms_rag::DEFAULT_EMBEDDING_MAX_BODY_CHARS),
            )?;
            rag::render_ingest_summary(output, &summary)
        }
        ProjectCommand::Status => {
            if !path.is_file() {
                if output.is_structured() {
                    output.print_structured(&serde_json::json!({
                        "db_path": path,
                        "index_exists": false,
                        "source": {"root": root, "indexable_notes": source.documents.len(), "missing_notes": source.documents.len(), "changed_notes": 0, "orphaned_index_notes": 0},
                    }))?;
                } else {
                    println!(
                        "No project index at {}. Run `pkms project index` from the project root.",
                        path.display()
                    );
                }
                return Ok(());
            }
            let status = source.status(&RagIndex::open(path)?)?;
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

pub(in crate::commands) fn index_path(root: &Path, relative_directory: &Path) -> Result<PathBuf> {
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
    for suffix in ["", "-wal", "-shm", "-journal"] {
        reject_symlink(&directory.join(format!("{INDEX_NAME}{suffix}")))?;
    }
    Ok(directory.join(INDEX_NAME))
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
