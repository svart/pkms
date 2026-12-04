use crate::cli::{Cli, OutputFormat};
use crate::config::{Config, ResolvedConfig, project::ProjectConfig};
use crate::environment::RuntimeInputs;
use crate::output::OutputContext;
use anyhow::Result;
use std::path::Path;
use std::process::ExitCode;

pub struct App {
    pub config: ResolvedConfig,
    pub output: OutputContext,
}

impl App {
    pub fn from_cli(
        cli: &Cli,
        runtime: RuntimeInputs,
        user_config: Option<Config>,
        project_root: Option<&Path>,
    ) -> Result<Self> {
        let output = OutputContext {
            format: cli.output_format.clone().unwrap_or(OutputFormat::Text),
        };
        #[cfg(feature = "web")]
        {
            let path = match &cli.command {
                crate::cli::Command::Serve(args) => args.path.clone(),
                crate::cli::Command::Project(args) => {
                    let path = crate::config::project::resolve_root(
                        args.path.as_deref(),
                        runtime.current_dir.as_deref(),
                    )?;
                    Some(path)
                }
                _ => None,
            };
            if let Some(path) = path {
                anyhow::ensure!(cli.db.is_none(), "--path cannot be used with --db");
                let config = Config::default().resolve(Some(path), runtime)?;
                return Ok(App { config, output });
            }
        }
        if let Some(root) = project_root {
            let local = ProjectConfig::load(root)?;
            let config = Config {
                new_notes_dir: local.new_notes_dir,
                ignore_patterns: local.ignore_patterns,
                #[cfg(feature = "rag")]
                rag: Some(crate::config::RagConfig {
                    rag_db: Some(pkms_rag::DEFAULT_RAG_DB.into()),
                    ..crate::config::RagConfig::default()
                }),
                ..Config::default()
            }
            .resolve(Some(root.to_owned()), runtime)?;
            return Ok(App { config, output });
        }
        let config = match user_config {
            Some(config) => config,
            None => Self::load_user_config(&runtime)?,
        }
        .resolve(cli.db.clone(), runtime)?;
        tracing::debug!(output_format = ?output.format, "app initialized");
        Ok(App { config, output })
    }

    pub fn load_user_config(runtime: &RuntimeInputs) -> Result<Config> {
        let config_path = runtime
            .config_dir
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Could not find XDG config directory"))?
            .join("pkms.toml");
        Config::load_from(&config_path)
    }
}

pub fn print_error(ctx: Option<&OutputContext>, err: &anyhow::Error) {
    if let Some(ctx) = ctx.filter(|ctx| ctx.is_structured()) {
        let output = serde_json::json!({"error": err.to_string()});
        if let Err(print_err) = ctx.print_structured(&output) {
            eprintln!("Error: {print_err}");
        }
    } else {
        eprintln!("Error: {err}");
    }
}

pub fn startup_error(ctx: &OutputContext, err: &anyhow::Error) -> ExitCode {
    if ctx.is_structured() {
        let output = serde_json::json!({"error": err.to_string()});
        if let Err(print_err) = ctx.print_structured(&output) {
            eprintln!("Error: {print_err}");
        }
    } else {
        eprintln!("Error: {err:#}");
    }
    ExitCode::from(2)
}

pub fn command_error(ctx: &OutputContext, err: &anyhow::Error) -> ExitCode {
    print_error(Some(ctx), err);
    ExitCode::from(1)
}
