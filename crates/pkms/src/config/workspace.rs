use super::Config;
use anyhow::{Context, Result, ensure};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet, VecDeque};
use std::path::{Component, Path, PathBuf};

mod linked;
pub(crate) use linked::resolve_linked;

pub(crate) type Links = BTreeMap<String, PathBuf>;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum SourceKind {
    #[default]
    Org,
    Project,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct SourceConfig {
    pub root: PathBuf,
    #[serde(default)]
    pub kind: SourceKind,
    #[serde(default)]
    pub include_paths: Vec<PathBuf>,
    #[serde(default)]
    pub ignore_patterns: Vec<String>,
    pub rag_db: Option<PathBuf>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct WorkspaceDefinition {
    pub home: String,
    #[serde(default)]
    pub imports: Vec<String>,
}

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
    pub kind: SourceKind,
    pub include_paths: Vec<PathBuf>,
    pub ignore_patterns: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub rag_db: Option<PathBuf>,
    pub via: Vec<String>,
    #[serde(skip)]
    pub todo_states: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub unavailable: Option<String>,
    #[cfg(feature = "rag")]
    #[serde(skip)]
    pub is_personal: bool,
}

impl Workspace {
    pub fn resolve(config: &Config, name: &str, config_dir: &Path) -> Result<Self> {
        let own = config
            .workspaces
            .get(name)
            .with_context(|| format!("Unknown workspace '{name}'"))?;
        let mut sources = Vec::new();
        let mut seen_workspaces = HashSet::new();
        let mut seen_sources = HashSet::new();
        let mut pending = VecDeque::from([vec![name.to_owned()]]);
        while let Some(via) = pending.pop_front() {
            let current = via.last().expect("import chain contains a workspace");
            if !seen_workspaces.insert(current.clone()) {
                continue;
            }
            let definition = config
                .workspaces
                .get(current)
                .with_context(|| format!("Unknown workspace import: {}", via.join(" -> ")))?;
            if seen_sources.insert(definition.home.as_str()) {
                let key = &definition.home;
                let source = config
                    .sources
                    .get(key)
                    .with_context(|| format!("Workspace '{current}' has unknown source '{key}'"))?;
                sources.push(WorkspaceSource::resolve(
                    key,
                    source,
                    via.clone(),
                    config_dir,
                )?);
            }
            for import in &definition.imports {
                let mut next = via.clone();
                next.push(import.clone());
                pending.push_back(next);
            }
        }
        Ok(Self {
            name: name.to_owned(),
            home: own.home.clone(),
            imports: own.imports.clone(),
            sources,
        })
    }
}

impl WorkspaceSource {
    fn resolve(
        name: &str,
        config: &SourceConfig,
        via: Vec<String>,
        config_dir: &Path,
    ) -> Result<Self> {
        ensure!(
            !name.is_empty()
                && name
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_')),
            "Invalid source name '{name}': use letters, digits, hyphens, and underscores"
        );
        ensure!(
            config
                .include_paths
                .iter()
                .all(|path| !path.as_os_str().is_empty()
                    && path.components().all(|c| matches!(c, Component::Normal(_)))),
            "Source '{name}' include_paths must be relative to its root"
        );
        let root = config_dir.join(&config.root);
        let (root, unavailable) = match root.canonicalize() {
            Ok(path) => {
                let error = std::fs::read_dir(&path)
                    .err()
                    .map(|error| error.to_string());
                (path, error)
            }
            Err(error) => (root, Some(error.to_string())),
        };
        Ok(Self {
            name: name.to_owned(),
            rag_db: config.rag_db.as_ref().map(|path| root.join(path)),
            root,
            kind: config.kind,
            include_paths: config.include_paths.clone(),
            ignore_patterns: config.ignore_patterns.clone(),
            via,
            todo_states: None,
            unavailable,
            #[cfg(feature = "rag")]
            is_personal: false,
        })
    }
}
