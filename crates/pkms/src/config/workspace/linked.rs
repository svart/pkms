use super::{SourceConfig, SourceKind, Workspace, WorkspaceSource};
use crate::{
    config::{Config, canonicalize_or_abs, project::ProjectConfig},
    environment::RuntimeInputs,
};
use anyhow::{Context, Result, ensure};
use std::{
    collections::{HashSet, VecDeque},
    path::{Path, PathBuf},
};

const PERSONAL: &str = "pkms";

pub(crate) fn resolve_linked(
    config: &Config,
    config_dir: &Path,
    runtime: &RuntimeInputs,
    requested: Option<&str>,
    project_root: Option<&Path>,
) -> Result<Option<Workspace>> {
    let graph = LinkedConfig {
        config,
        config_dir,
        home_dir: runtime.home_dir.as_deref(),
        personal_root: config
            .db_root
            .as_deref()
            .map(|path| resolve_path(path, config_dir, runtime.home_dir.as_deref()))
            .transpose()?,
    };
    let mut direct = Vec::new();
    if let Some(links) = &config.links {
        for (alias, path) in links {
            direct.push((alias.as_str(), graph.path(path, config_dir)?));
        }
    }

    let select_personal = || {
        graph
            .personal_root
            .clone()
            .map(|root| (PERSONAL.to_owned(), root))
            .context("Set default_project in pkms.toml to use the personal workspace")
    };
    let start = if let Some(name) = requested {
        if name == PERSONAL && config.links.is_some() {
            Some(select_personal()?)
        } else {
            direct
                .into_iter()
                .find(|(alias, _)| *alias == name)
                .map(|(_, root)| (name.to_owned(), root))
        }
    } else if let Some(root) = project_root {
        let name = direct
            .iter()
            .find_map(|(alias, path)| (path == root).then_some((*alias).to_owned()))
            .unwrap_or_else(|| {
                if Some(root) == graph.personal_root.as_deref() {
                    return PERSONAL.to_owned();
                }
                root.file_name()
                    .and_then(|name| name.to_str())
                    .filter(|name| !name.starts_with('.'))
                    .unwrap_or("project")
                    .chars()
                    .map(|ch| {
                        if ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_') {
                            ch
                        } else {
                            '-'
                        }
                    })
                    .collect()
            });
        Some((name, root.to_owned()))
    } else {
        let mut local = None;
        if let Some(cwd) = &runtime.current_dir {
            for root in cwd.ancestors() {
                if Some(root) == graph.personal_root.as_deref() {
                    break;
                }
                if let Some((alias, _)) = direct.iter().find(|(_, path)| path == root) {
                    local = Some(((*alias).to_owned(), root.to_owned()));
                    break;
                }
            }
        }
        if local.is_some() {
            local
        } else if config.links.is_some()
            || graph
                .personal_root
                .as_deref()
                .is_some_and(|root| root.join(crate::config::project::PROJECT_CONFIG).is_file())
        {
            Some(select_personal()?)
        } else {
            None
        }
    };
    start
        .map(|(name, root)| graph.resolve(name, root))
        .transpose()
}

struct LinkedConfig<'a> {
    config: &'a Config,
    config_dir: &'a Path,
    home_dir: Option<&'a Path>,
    personal_root: Option<PathBuf>,
}

impl LinkedConfig<'_> {
    fn resolve(&self, name: String, root: PathBuf) -> Result<Workspace> {
        let mut workspace = Workspace {
            home: name.clone(),
            name: name.clone(),
            imports: Vec::new(),
            sources: Vec::new(),
        };
        let mut seen_roots = HashSet::new();
        let mut seen_names = HashSet::new();
        let mut pending = VecDeque::from([(root, vec![name])]);
        while let Some((root, via)) = pending.pop_front() {
            if !seen_roots.insert(root.clone()) {
                continue;
            }
            let alias = via.last().expect("link chain contains a workspace");
            let personal = Some(&root) == self.personal_root.as_ref();
            let kind = if personal {
                SourceKind::Org
            } else {
                SourceKind::Project
            };
            ensure!(
                seen_names.insert(alias.clone()),
                "Workspace '{}' reaches multiple directories named '{alias}'",
                workspace.name
            );
            let local = if root.is_dir() {
                ProjectConfig::load(&root)?
            } else {
                ProjectConfig::default()
            };
            let source = WorkspaceSource::resolve(
                alias,
                &SourceConfig {
                    root,
                    kind,
                    include_paths: Vec::new(),
                    ignore_patterns: local
                        .ignore_patterns
                        .unwrap_or_else(|| self.config.ignore_patterns.clone().unwrap_or_default()),
                    rag_db: None,
                },
                via.clone(),
                self.config_dir,
            )?;
            let source = WorkspaceSource {
                todo_states: local
                    .agenda
                    .or_else(|| self.config.agenda.clone())
                    .map(|agenda| {
                        agenda
                            .open_todo_states
                            .into_iter()
                            .chain(agenda.closed_todo_states)
                            .collect()
                    }),
                ..source
            };
            #[cfg(feature = "rag")]
            let source = WorkspaceSource {
                is_personal: personal,
                ..source
            };
            if source.unavailable.is_none() {
                let (links, base) = if personal && local.links.is_none() {
                    (self.config.links.clone(), self.config_dir)
                } else {
                    (local.links, source.root.as_path())
                };
                if let Some(links) = links {
                    if via.len() == 1 {
                        workspace.imports.extend(links.keys().cloned());
                    }
                    for (alias, path) in links {
                        let mut chain = via.clone();
                        chain.push(alias);
                        pending.push_back((self.path(&path, base)?, chain));
                    }
                }
            }
            workspace.sources.push(source);
        }
        Ok(workspace)
    }

    fn path(&self, path: &Path, base: &Path) -> Result<PathBuf> {
        resolve_path(path, base, self.home_dir)
    }
}

fn resolve_path(path: &Path, base: &Path, home_dir: Option<&Path>) -> Result<PathBuf> {
    ensure!(
        !path.as_os_str().is_empty(),
        "Workspace path cannot be empty"
    );
    let path = if let Ok(relative) = path.strip_prefix("~") {
        home_dir
            .context("Cannot expand '~' without a home directory")?
            .join(relative)
    } else {
        base.join(path)
    };
    Ok(canonicalize_or_abs(&path, Some(base)))
}
