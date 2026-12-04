use crate::cli::{ProjectArgs, ProjectCommand};
use crate::command_context::CommandContext;
use anyhow::Result;
use pkms_web::Project;
use std::path::Path;
use std::process::ExitCode;

#[cfg(feature = "rag")]
pub(super) mod retrieval;

pub fn run(context: &CommandContext<'_>, args: &ProjectArgs) -> Result<ExitCode> {
    #[cfg(feature = "rag")]
    if matches!(
        &args.command,
        ProjectCommand::Index | ProjectCommand::Status | ProjectCommand::Retrieve { .. }
    ) {
        retrieval::run(context, &args.command, None)?;
        return Ok(ExitCode::SUCCESS);
    }
    let output = context.output();
    let project = Project::scan(context.config().resolved_db_root())?;
    match &args.command {
        ProjectCommand::Check { path_prefix } => {
            let report = project.check(path_prefix.as_deref().unwrap_or_else(|| Path::new("")));
            if output.is_ndjson() {
                output.print_ndjson(&report.diagnostics)?;
                for path in &report.pdfs_unchecked {
                    eprintln!("Unchecked PDF page count: {path}");
                }
            } else if output.is_structured() {
                output.print_json(&report)?;
            } else {
                for diagnostic in &report.diagnostics {
                    let line = diagnostic
                        .line
                        .map(|line| format!(":{line}"))
                        .unwrap_or_default();
                    println!(
                        "{}{line} → {} ({})",
                        diagnostic.source, diagnostic.target, diagnostic.reason
                    );
                }
                println!(
                    "{} finding(s), {} PDF page link(s) checked, {} PDF(s) unchecked.",
                    report.diagnostics.len(),
                    report.pdf_pages_checked,
                    report.pdfs_unchecked.len(),
                );
                for path in &report.pdfs_unchecked {
                    println!("Unchecked PDF page count: {path}");
                }
            }
            if !report.diagnostics.is_empty() {
                return Ok(ExitCode::FAILURE);
            }
        }
        ProjectCommand::Search {
            query,
            path_prefix,
            limit,
        } => {
            let hits = project.search(
                query,
                path_prefix.as_deref().unwrap_or_else(|| Path::new("")),
                *limit,
            );
            if output.is_ndjson() {
                output.print_ndjson(&hits)?;
            } else if output.is_structured() {
                output.print_json(&hits)?;
            } else {
                for hit in hits {
                    println!("{}:{}  {}", hit.path, hit.line, hit.text);
                    if let Some(pdf) = hit.pdf {
                        println!("  {}#page={}", pdf.path, pdf.page);
                    }
                }
            }
        }
        ProjectCommand::Links { document } | ProjectCommand::Backlinks { document } => {
            let incoming = matches!(args.command, ProjectCommand::Backlinks { .. });
            let links = project.links(document, incoming)?;
            if output.is_ndjson() {
                output.print_ndjson(&links)?;
            } else if output.is_structured() {
                output.print_json(&links)?;
            } else {
                for link in links {
                    let source_line = link
                        .source_line
                        .map(|line| format!(":{line}"))
                        .unwrap_or_default();
                    let target_location = link
                        .target_line
                        .map(|line| format!(":{line}"))
                        .or_else(|| link.fragment.map(|fragment| format!("#{fragment}")))
                        .unwrap_or_default();
                    println!(
                        "{}{source_line} → {}{target_location} ({})",
                        link.source, link.target, link.kind
                    );
                    if let (Some(evidence), Some(path), Some(line)) =
                        (link.evidence, link.evidence_path, link.evidence_line)
                    {
                        println!("  {path}:{line}  {evidence}");
                    }
                }
            }
        }
        #[cfg(feature = "rag")]
        ProjectCommand::Index | ProjectCommand::Status | ProjectCommand::Retrieve { .. } => {
            unreachable!()
        }
    }
    Ok(ExitCode::SUCCESS)
}
