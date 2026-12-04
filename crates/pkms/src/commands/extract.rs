use crate::cli::ExtractArgs;
use crate::command_context::CommandContext;
use crate::output::OutputContext;
use anyhow::{Context, Result};
use pkms_db::commands::{
    extract::{self, ExtractOptions, ExtractOutput},
    extract_markdown::{self, LinkedRoot},
};

fn options_from_args(args: &ExtractArgs) -> Result<ExtractOptions> {
    let heading_uuid = uuid::Uuid::parse_str(&args.section)
        .map_err(|_| anyhow::anyhow!("Invalid UUID format: {}", args.section))?
        .to_string();
    Ok(ExtractOptions {
        heading_uuid,
        new_name: args.new_name.clone(),
        apply: args.apply,
    })
}

pub fn run(ctx: &CommandContext<'_>, args: &ExtractArgs) -> Result<()> {
    let config = ctx.config().note_creation_config();
    if args.section.contains('#') {
        let runtime = ctx.config().runtime_inputs();
        let user = crate::app::App::load_user_config(runtime)?;
        let config_dir = runtime
            .config_dir
            .as_deref()
            .context("Could not find XDG config directory")?;
        let root = config.org.db_root.canonicalize()?;
        let linked = crate::config::workspace::resolve_linked(
            &user,
            config_dir,
            runtime,
            None,
            Some(&root),
        )?;
        let linked: Vec<_> = linked
            .into_iter()
            .flat_map(|workspace| workspace.sources)
            .filter(|source| source.root != root)
            .map(|source| LinkedRoot {
                root: source.root,
                ignore_patterns: source.ignore_patterns,
            })
            .collect();
        let report = extract_markdown::execute(
            &config,
            &args.section,
            args.new_name.as_deref(),
            &linked,
            args.apply,
        )?;
        if ctx.output().is_structured() {
            return ctx.output().print_structured(&report);
        }
        println!("{} → {}", report.source.display(), report.target.display());
        for path in &report.files_to_update {
            println!("Update {}", path.display());
        }
        for path in &report.blockers {
            println!("Linked project requires an edit to {}", path.display());
        }
        if !report.applied {
            println!("Use --apply to write the extraction.");
        }
        return Ok(());
    }
    let output = extract::execute(&config, &options_from_args(args)?)?;
    render(ctx.output(), &output)
}

fn render(ctx: &OutputContext, output: &ExtractOutput) -> Result<()> {
    if ctx.is_structured() {
        ctx.print_structured(output)?;
    } else {
        print!("{}", extract::render_text(output));
    }

    Ok(())
}
