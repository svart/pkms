use super::{analytics, catalog, links};
use crate::{
    cli::ServeArgs,
    commands::serve::announce_start,
    config::{ResolvedConfig, workspace::Workspace},
    editor,
    output::OutputContext,
};
use anyhow::Result;
use pkms_web::{LinkedDocument, LinkedTarget, LinkedView, NoteInventory, Project, ServeOptions};
use std::path::{Path, PathBuf};

pub(in crate::commands) struct View<W> {
    workspace: W,
    home_dir: Option<PathBuf>,
    initial_line: Option<usize>,
}

#[cfg(feature = "rag")]
impl View<Workspace> {
    pub(in crate::commands) fn for_project(
        workspace: Workspace,
        home_dir: Option<PathBuf>,
    ) -> Self {
        Self {
            workspace,
            home_dir,
            initial_line: None,
        }
    }
}

impl<W: std::borrow::Borrow<Workspace> + Sync> LinkedView for View<W> {
    fn load(&self) -> Result<Project> {
        let catalog = catalog::load(self.workspace.borrow())?;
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
        for edge in links::collect(&catalog, self.home_dir.as_deref()) {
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
                            line: (target.line > 1
                                || edge.declared_target.contains('#')
                                || edge.declared_target.contains("::"))
                            .then_some(target.line),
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
        for source in &self.workspace.borrow().sources {
            entries.extend(pkms_db::project::inventory_with_rules(
                &source.root,
                &[],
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
    config: &ResolvedConfig,
    args: &ServeArgs,
    output: &OutputContext,
) -> Result<()> {
    let root = &workspace.sources[0].root;
    let runtime = config.runtime_inputs();
    let config = config.web_command_config();

    let mut target = None;
    let mut initial_line = None;
    if let Some(requested) = args.target.as_deref() {
        let catalog = catalog::load(workspace)?;
        let alternate = canonical_startup_path(root, runtime.current_dir.as_deref(), requested);
        let location = catalog::resolve(workspace, &catalog, requested).or_else(|error| {
            let Some(alternate) = alternate.as_deref().and_then(Path::to_str) else {
                return Err(error);
            };
            catalog::resolve(workspace, &catalog, alternate).map_err(|_| error)
        });
        let (reference, line) = match location {
            Ok(selection) => {
                let doc = selection.document;
                let primary = analytics::unique_documents(&catalog)
                    .find(|entry| entry.path == doc.path)
                    .unwrap_or(doc);
                (
                    primary.destination(selection.line, None).reference,
                    selection.line,
                )
            }
            Err(error) => {
                // An explicitly opened file outside the selected sources has its own reader.
                let Some(path) = alternate.filter(|path| {
                    !workspace
                        .sources
                        .iter()
                        .any(|source| path.starts_with(&source.root))
                        && path.extension().is_some_and(|ext| {
                            ["org", "md", "markdown"]
                                .iter()
                                .any(|kind| ext.eq_ignore_ascii_case(kind))
                        })
                }) else {
                    return Err(error);
                };
                return pkms_web::serve(
                    &config,
                    &ServeOptions {
                        target: Some(path.to_string_lossy().into_owned()),
                        host: args.host.clone(),
                        port: args.port,
                    },
                    editor::open_target,
                    editor::DEFAULT_EDITOR,
                    |starting| announce_start(output, args.open, starting),
                );
            }
        };
        target = Some(reference);
        initial_line = (line > 1).then_some(line);
    }
    let view = View {
        workspace,
        home_dir: config.org.home_dir.clone(),
        initial_line,
    };
    let opts = ServeOptions {
        target,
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

fn canonical_startup_path(root: &Path, cwd: Option<&Path>, requested: &str) -> Option<PathBuf> {
    let candidate = Path::new(requested);
    [
        Some(root.join(candidate)),
        cwd.map(|cwd| cwd.join(candidate)),
    ]
    .into_iter()
    .flatten()
    .find_map(|path| path.canonicalize().ok().filter(|path| path.is_file()))
}
