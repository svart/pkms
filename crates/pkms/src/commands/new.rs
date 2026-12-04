use crate::cli::{NewArgs, NoteFormat};
use crate::command_context::CommandContext;
use crate::output::OutputContext;
use anyhow::{Context, Result};
use pkms_db::commands::{
    new::{self, NewOptions, NewOutput},
    new_markdown,
};
use std::io::Read;
use std::path::Path;

fn options_from_args(args: &NewArgs) -> Result<NewOptions> {
    Ok(NewOptions {
        title: args.title.clone(),
        create: args.create,
        tags: args.tags.clone(),
        aliases: args.aliases.clone(),
        heading: args.heading.clone(),
        body: args.body.as_deref().map(read_body).transpose()?,
    })
}

fn read_body(source: &Path) -> Result<String> {
    if source == Path::new("-") {
        let mut body = String::new();
        std::io::stdin()
            .read_to_string(&mut body)
            .context("Failed to read note body from stdin")?;
        Ok(body)
    } else {
        std::fs::read_to_string(source)
            .with_context(|| format!("Failed to read note body from {}", source.display()))
    }
}

pub fn run(ctx: &CommandContext<'_>, args: &NewArgs) -> Result<()> {
    let opts = options_from_args(args)?;
    let config = ctx.config().note_creation_config();
    let existing = if args.heading.is_some() && args.format != Some(NoteFormat::Org) {
        new_markdown::find_markdown_heading_target(&config, &args.title)?
    } else {
        None
    };
    if existing.is_some() || args.format == Some(NoteFormat::Markdown) {
        let output = new_markdown::execute(&config, &opts, existing.as_deref())?;
        if ctx.output().is_structured() {
            return ctx.output().print_structured(&output);
        }
        println!("{}", output.path.display());
        if let Some(heading) = output.heading {
            println!(
                "Heading {} at line {} (#{}).",
                heading.title, heading.line, heading.anchor
            );
        }
        if !output.created {
            println!("Dry-run (use --create to write).");
        }
        return Ok(());
    }
    let output = new::execute(&config, &opts)?;
    render(ctx.output(), &output)
}

fn render(ctx: &OutputContext, output: &NewOutput) -> Result<()> {
    if ctx.is_structured() {
        ctx.print_structured(output)?;
    } else {
        print!("{}", new::render_text(output));
    }

    Ok(())
}
