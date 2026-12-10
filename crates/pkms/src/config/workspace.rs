use super::{Config, ResolvedConfig, canonicalize_or_abs, project::ProjectConfig};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};

pub(crate) type Links = BTreeMap<String, PathBuf>;

#[derive(Serialize)]
pub(crate) struct Workspace {
    pub name: String,
    pub home: String,
    pub imports: Vec<String>,
    pub sources: Vec<WorkspaceSource>,
}

#[derive(Serialize)]
pub(crate) struct WorkspaceSource {
    pub name: String,
    pub root: PathBuf,
    pub ignore_patterns: Vec<String>,
    #[serde(skip)]
    pub allow_overlinks: bool,
    pub via: Vec<String>,
    #[serde(skip)]
    pub todo_states: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
}

impl Workspace {
    pub fn load(user: &Config, config: &ResolvedConfig) -> Result<Self> {
        let home = root_name(&config.db_root);
        let mut workspace = Self {
            home: home.clone(),
            name: home.clone(),
            imports: Vec::new(),
            sources: Vec::new(),
        };
        let mut seen_roots = HashSet::new();
        let mut seen_names = HashMap::new();
        let mut pending = VecDeque::from([(config.db_root.clone(), vec![home])]);
        while let Some((root, via)) = pending.pop_front() {
            let name = via.last().expect("project chain contains a root");
            ensure!(
                !name.is_empty()
                    && name.bytes().all(|byte| {
                        byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_')
                    }),
                "Invalid project name '{name}': use letters, digits, hyphens, and underscores"
            );
            ensure!(
                seen_names
                    .get(name)
                    .is_none_or(|previous| previous == &root),
                "Project '{}' reaches multiple directories named '{name}'",
                workspace.home
            );
            seen_names
                .entry(name.clone())
                .or_insert_with(|| root.clone());
            if !seen_roots.insert(root.clone()) {
                continue;
            }
            let unavailable = std::fs::read_dir(&root)
                .err()
                .map(|error| error.to_string());
            let local = if unavailable.is_some() {
                ProjectConfig::default()
            } else {
                ProjectConfig::load(&root)?
            };
            let todo_states = local.agenda.or_else(|| user.agenda.clone()).map(|agenda| {
                agenda
                    .open_todo_states
                    .into_iter()
                    .chain(agenda.closed_todo_states)
                    .collect()
            });
            if let Some(links) = local.links {
                if via.len() == 1 {
                    workspace.imports.extend(links.keys().cloned());
                }
                for (alias, path) in links {
                    let target =
                        resolve_link(&path, &root, config.runtime_inputs().home_dir.as_deref())?;
                    let chain = via.iter().cloned().chain([alias]).collect();
                    pending.push_back((target, chain));
                }
            }
            workspace.sources.push(WorkspaceSource {
                name: name.clone(),
                root,
                ignore_patterns: local
                    .ignore_patterns
                    .or_else(|| user.ignore_patterns.clone())
                    .unwrap_or_default(),
                via,
                allow_overlinks: local.check.allow_overlinks,
                todo_states,
                unavailable,
            });
        }
        Ok(workspace)
    }
}

fn root_name(root: &Path) -> String {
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
}

fn resolve_link(path: &Path, base: &Path, home_dir: Option<&Path>) -> Result<PathBuf> {
    ensure!(!path.as_os_str().is_empty(), "Project link cannot be empty");
    let path = if let Ok(relative) = path.strip_prefix("~") {
        home_dir
            .context("Cannot expand '~' without a home directory")?
            .join(relative)
    } else {
        base.join(path)
    };
    Ok(canonicalize_or_abs(&path, Some(base)))
}
