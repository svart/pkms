use crate::app::{self, App};
use crate::cli::{Cli, Command, OutputFormat};
use crate::command_context::CommandContext;
use crate::commands;
use crate::config;
use crate::environment::RuntimeInputs;
use crate::input;
use crate::output::OutputContext;
use anyhow::Result;
use std::process::ExitCode;

pub fn run(cli: &Cli) -> ExitCode {
    tracing::debug!(command = cli.command.name(), "dispatching command");
    let runtime = RuntimeInputs::capture();
    let output = OutputContext {
        format: cli.output_format.clone().unwrap_or(OutputFormat::Text),
    };
    if matches!(cli.command, Command::InitConfig) {
        let root = cli
            .db
            .as_deref()
            .map(|root| config::canonicalize_or_abs(root, runtime.current_dir.as_deref()));
        return match init_config(root.as_deref(), runtime.config_dir.as_deref(), &output) {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => app::command_error(&output, &error),
        };
    }
    let explicit = cli.db.clone().or_else(|| {
        runtime
            .var_os("PKMS_PROJECT_ROOT")
            .map(std::path::PathBuf::from)
    });
    let project_root = if cli.workspace.is_some() {
        None
    } else if let Some(path) = &explicit {
        let root = config::canonicalize_or_abs(path, runtime.current_dir.as_deref());
        root.join(config::project::PROJECT_CONFIG)
            .is_file()
            .then_some(root)
    } else {
        runtime
            .current_dir
            .as_deref()
            .and_then(config::project::find_root)
            .map(std::path::Path::to_path_buf)
    };
    let mut user_config = None;
    if cli.workspace.is_some()
        || ((explicit.is_none() || project_root.is_some())
            && commands::workspace::implicit_scope(cli))
    {
        let config = match App::load_user_config(&runtime) {
            Ok(config) => config,
            Err(error) => return app::startup_error(&output, &error),
        };
        match commands::workspace::select(cli, &config, &runtime, project_root.as_deref()) {
            Ok(Some(workspace)) => {
                return match commands::workspace::run(cli, &workspace, &config, &runtime, &output) {
                    Ok(code) => code,
                    Err(error) => app::command_error(&output, &error),
                };
            }
            Ok(None) => user_config = Some(config),
            Err(error) => return app::command_error(&output, &error),
        }
    }
    let app = match App::from_cli(cli, runtime, user_config, project_root.as_deref()) {
        Ok(app) => app,
        Err(e) => return app::startup_error(&output, &e),
    };

    let command_ctx = CommandContext::new(&app.config, &app.output);
    match dispatch(cli, &command_ctx, project_root.is_some()) {
        Ok(code) => {
            tracing::debug!(command = cli.command.name(), "command completed");
            code
        }
        Err(e) => {
            tracing::error!(command = cli.command.name(), error = %e, "command failed");
            app::command_error(&app.output, &e)
        }
    }
}

fn dispatch(cli: &Cli, command_ctx: &CommandContext<'_>, local_project: bool) -> Result<ExitCode> {
    #[cfg(not(feature = "rag"))]
    let _ = local_project;
    Ok(match &cli.command {
        Command::Check(args) => {
            commands::check::run(command_ctx, &commands::check::options_from_args(args))?
        }
        Command::Validate(args) => {
            let targets = input::resolve_targets(&args.target, args.from_stdin)?;
            success(commands::validate::run(
                command_ctx,
                &commands::validate::ValidateOptions { targets },
            ))?
        }
        Command::Stats(args) => success(commands::stats::run(
            command_ctx,
            &commands::stats::options_from_args(args),
        ))?,
        Command::Orphans(args) => success(commands::orphans::run(
            command_ctx,
            &commands::orphans::options_from_args(command_ctx, args),
        ))?,
        Command::Info => success(commands::info::run(command_ctx))?,
        Command::InitConfig => unreachable!("init-config does not load a project"),
        Command::Resolve(args) => success(commands::resolve::run(
            command_ctx,
            &commands::resolve::options_from_args(command_ctx, args),
        ))?,
        Command::Fix(args) => success(commands::fix::run(command_ctx, args))?,
        Command::Suggest(args) => {
            let targets = input::resolve_targets(&args.target, args.from_stdin)?;
            success(commands::suggest::run(
                command_ctx,
                &commands::suggest::SuggestOptions {
                    targets,
                    limit: if args.all {
                        None
                    } else {
                        Some(args.limit.unwrap_or(10))
                    },
                    exclude_orphans: args.exclude_orphans,
                    scope_filter: commands::scope::filter_from_args(
                        &args.scope,
                        command_ctx.config(),
                    ),
                },
            ))?
        }
        Command::Mentions(args) => success(commands::mentions::run(
            command_ctx,
            &commands::mentions::options_from_args(args)?,
        ))?,
        Command::New(args) => success(commands::new::run(command_ctx, args))?,
        Command::Extract(args) => success(commands::extract::run(command_ctx, args))?,
        Command::Get(args) => {
            let targets = input::resolve_targets(&args.target, args.from_stdin)?;
            success(commands::get::run(
                command_ctx,
                &commands::get::GetOptions {
                    targets,
                    show_links: args.links,
                    show_headings: args.headings,
                    heading: args.heading.clone(),
                    no_content: args.no_content,
                    encoding: args.encoding,
                },
            ))?
        }
        Command::Open(_) => anyhow::bail!("open requires --workspace"),
        Command::Query(args) => success(commands::query::run(
            command_ctx,
            &commands::query::options_from_args(args, command_ctx.config())?,
        ))?,
        Command::Task(args) => commands::task::run(command_ctx, &args.command)?,
        Command::Tags(args) => success(commands::tags::run(command_ctx, args))?,
        #[cfg(feature = "rag")]
        Command::Rag(args) => success(commands::rag::run(
            command_ctx,
            &args.command,
            local_project,
        ))?,
        Command::Path(args) => success(commands::path::run(
            command_ctx,
            &commands::path::options_from_args(args),
        ))?,
        #[cfg(feature = "web")]
        Command::Serve(args) => success(commands::serve::run(command_ctx, args))?,
        #[cfg(feature = "web")]
        Command::Project(args) => commands::project::run(command_ctx, args)?,
    })
}

fn success(result: Result<()>) -> Result<ExitCode> {
    result.map(|()| ExitCode::SUCCESS)
}

fn init_config(
    db: Option<&std::path::Path>,
    config_dir: Option<&std::path::Path>,
    ctx: &OutputContext,
) -> Result<()> {
    let config_path = config_dir
        .ok_or_else(|| anyhow::anyhow!("Could not find XDG config directory"))?
        .join("pkms.toml");
    if config_path.exists() {
        anyhow::bail!("Config already exists at {}", config_path.display());
    }
    let content = config::generate_default_config(db);
    use std::io::Write as _;
    std::fs::create_dir_all(config_path.parent().unwrap())?;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(&config_path)?
        .write_all(content.as_bytes())?;
    if ctx.is_structured() {
        ctx.print_structured(&serde_json::json!({"created": config_path.to_string_lossy()}))?;
    } else {
        println!("Created config at {}", config_path.display());
    }
    Ok(())
}
