use crate::cli::ServeArgs;
use crate::command_context::CommandContext;
use crate::editor;
use anyhow::Result;
use std::io::Write;
use std::process::Command;

pub fn run(ctx: &CommandContext<'_>, args: &ServeArgs) -> Result<()> {
    let config = ctx.config().web_command_config();
    let output = ctx.output();
    let opts = pkms_web::ServeOptions {
        target: args.target.clone(),
        project: args.path.is_some(),
        host: args.host.clone(),
        port: args.port,
    };

    pkms_web::serve(
        &config,
        &opts,
        editor::open_target,
        editor::DEFAULT_EDITOR,
        |started| announce_start(output, args.open, started),
    )
}

pub(super) fn announce_start(
    output: &crate::output::OutputContext,
    open: bool,
    started: &pkms_web::ServeStarted,
) -> Result<()> {
    if output.is_structured() {
        output.print_structured(started)?;
    } else {
        println!("Serving {}", started.url);
    }
    std::io::stdout().flush()?;
    if open {
        open_in_browser(&started.url);
    }
    Ok(())
}

fn open_in_browser(url: &str) {
    let mut command = browser_command(url);
    let program = command.get_program().to_string_lossy().into_owned();
    // Spawn without waiting: some openers stay alive until the browser exits,
    // and waiting here would block the server's accept loop.
    if let Err(err) = command.spawn() {
        eprintln!("Failed to open browser ({program}): {err}");
    }
}

fn browser_command(url: &str) -> Command {
    if cfg!(target_os = "macos") {
        let mut command = Command::new("open");
        command.arg(url);
        command
    } else if cfg!(target_os = "windows") {
        let mut command = Command::new("cmd");
        command.args(["/C", "start", "", url]);
        command
    } else {
        let mut command = Command::new("xdg-open");
        command.arg(url);
        command
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn browser_command_passes_url_to_platform_opener() {
        let url = "http://127.0.0.1:8765/?id=aaaaaaaa-aaaa-4aaa-aaaa-aaaaaaaaaaaa";
        let command = browser_command(url);
        let args: Vec<String> = command
            .get_args()
            .map(|arg| arg.to_string_lossy().into_owned())
            .collect();

        if cfg!(target_os = "macos") {
            assert_eq!(command.get_program(), "open");
            assert_eq!(args, [url]);
        } else if cfg!(target_os = "windows") {
            assert_eq!(command.get_program(), "cmd");
            assert_eq!(args, ["/C", "start", "", url]);
        } else {
            assert_eq!(command.get_program(), "xdg-open");
            assert_eq!(args, [url]);
        }
    }
}
