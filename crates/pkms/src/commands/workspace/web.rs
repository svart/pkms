use super::{analytics, catalog, links};
use crate::{
    cli::ServeArgs,
    commands::serve::announce_start,
    config::{Config, workspace::Workspace},
    editor,
    environment::RuntimeInputs,
    output::OutputContext,
};
use anyhow::{Result, ensure};
use pkms_web::{LinkedDocument, LinkedTarget, LinkedView, NoteInventory, Project, ServeOptions};
use std::path::Path;

struct View<'a> {
    workspace: &'a Workspace,
    home_dir: Option<&'a Path>,
    initial_line: Option<usize>,
}

impl LinkedView for View<'_> {
    fn load(&self) -> Result<Project> {
        let catalog = catalog::load(self.workspace)?;
        let mut owners = std::collections::BTreeMap::new();
        let documents = analytics::unique_documents(&catalog)
            .map(|doc| {
                let reference = doc.destination(1, None).reference;
                owners.insert(
                    doc.path.as_path(),
                    (reference.clone(), doc.source.name.as_str()),
                );
                let relative = doc
                    .path
                    .strip_prefix(&doc.source.root)?
                    .to_str()
                    .ok_or_else(|| anyhow::anyhow!("Unsupported document path"))?;
                let document = catalog.projects[doc.source.name.as_str()]
                    .document(relative)
                    .ok_or_else(|| {
                        anyhow::anyhow!("Document missing from the project inventory: {relative}")
                    })?;
                Ok(LinkedDocument {
                    reference,
                    source: &doc.source.name,
                    root: &doc.source.root,
                    document,
                })
            })
            .collect::<Result<Vec<_>>>()?;
        let mut project = Project::from_linked_documents(documents);
        for doc in &catalog.documents {
            let (reference, owner) = &owners[doc.path.as_path()];
            if owner != &doc.source.name {
                project.add_linked_alias(doc.destination(1, None).reference, reference);
            }
        }
        for edge in links::collect(&catalog, self.home_dir) {
            let (source, owner) = &owners[edge.source.path];
            if edge.source.source != *owner && matches!(edge.kind, "asset" | "link") {
                continue;
            }
            if let Some(issue) = edge.issue {
                project.add_linked_diagnostic(
                    source,
                    &edge.declared_target,
                    edge.source.line,
                    issue,
                );
                continue;
            }

            match edge.kind {
                "asset" => {
                    let Some(asset) = &edge.asset else { continue };
                    project.add_linked_target(
                        source,
                        &edge.declared_target,
                        LinkedTarget::Asset {
                            path: &asset.path,
                            fragment: asset.fragment.as_deref(),
                        },
                    );
                }
                "link" => {
                    let Some(target) = &edge.target else {
                        continue;
                    };
                    let reference = owners[target.path].0.as_str();
                    project.add_linked_target(
                        source,
                        &edge.declared_target,
                        LinkedTarget::Document {
                            reference,
                            line: (target.line > 1).then_some(target.line),
                        },
                    );
                }
                kind => {
                    let Some(target) = &edge.target else {
                        continue;
                    };
                    let target = owners[target.path].0.as_str();
                    let evidence = edge
                        .evidence
                        .as_ref()
                        .zip(edge.evidence_text)
                        .map(|(loc, text)| (owners[loc.path].0.as_str(), loc.line, text));
                    project.add_linked_relation(source, target, kind, evidence);
                }
            }
        }
        project.finish_linked_view();
        Ok(project)
    }

    fn inventory(&self) -> Result<NoteInventory> {
        let mut entries = Vec::new();
        for source in &self.workspace.sources {
            entries.extend(pkms_db::project::inventory_with_rules(
                &source.root,
                &source.include_paths,
                &source.ignore_patterns,
            )?);
        }
        entries.sort();
        entries.dedup();
        Ok(entries)
    }

    fn initial_line(&self) -> Option<usize> {
        self.initial_line
    }
}

pub(super) fn serve(
    workspace: &Workspace,
    config: &Config,
    runtime: &RuntimeInputs,
    args: &ServeArgs,
    output: &OutputContext,
) -> Result<()> {
    ensure!(
        args.path.is_none(),
        "--workspace cannot be used with --path"
    );
    let root = workspace.sources[0].root.clone();
    let config = config
        .clone()
        .resolve(Some(root), runtime.clone())?
        .web_command_config();
    let location = args
        .target
        .as_deref()
        .map(|target| {
            let catalog = catalog::load(workspace)?;
            let selection = catalog::resolve(workspace, &catalog, target)?;
            let doc = selection.document;
            let line = selection.line;
            let primary = analytics::unique_documents(&catalog)
                .find(|entry| entry.path == doc.path)
                .unwrap_or(doc);
            Ok::<_, anyhow::Error>((primary.destination(line, None).reference, line))
        })
        .transpose()?;
    let (target, initial_line) = location.map_or((None, None), |(target, line)| {
        (Some(target), (line > 1).then_some(line))
    });
    let view = View {
        workspace,
        home_dir: config.org.home_dir.as_deref(),
        initial_line,
    };
    let opts = ServeOptions {
        target,
        project: true,
        host: args.host.clone(),
        port: args.port,
    };
    pkms_web::serve_linked(
        &config,
        &opts,
        editor::open_target,
        editor::DEFAULT_EDITOR,
        &view,
        |starting| announce_start(output, args.open, starting),
    )
}
