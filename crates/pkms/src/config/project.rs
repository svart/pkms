use anyhow::{Context, Result};
use std::path::{Path, PathBuf};

const PROJECT_CONFIG: &str = ".pkms.toml";

pub(crate) fn resolve_root(explicit: Option<&Path>, cwd: Option<&Path>) -> Result<PathBuf> {
    if let Some(path) = explicit {
        return Ok(path.to_owned());
    }
    let cwd = cwd.context("Cannot determine the current project directory")?;
    for directory in cwd.ancestors() {
        if directory.join(PROJECT_CONFIG).is_file() {
            return Ok(directory.to_owned());
        }
        // A nested repository has its own project scope.
        if directory.join(".git").exists() {
            break;
        }
    }
    Ok(cwd.to_owned())
}

#[cfg(feature = "rag")]
#[derive(serde::Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProjectConfig {
    #[serde(default)]
    pub(crate) rag: ProjectRagConfig,
}

#[cfg(feature = "rag")]
impl ProjectConfig {
    pub(crate) fn load(root: &Path) -> Result<Self> {
        let config = root.join(PROJECT_CONFIG);
        match std::fs::read_to_string(&config) {
            Ok(raw) => toml::from_str(&raw)
                .with_context(|| format!("Failed to parse project config {}", config.display())),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(Self::default()),
            Err(error) => Err(error)
                .with_context(|| format!("Failed to read project config {}", config.display())),
        }
    }
}

#[cfg(feature = "rag")]
#[derive(serde::Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProjectRagConfig {
    pub(crate) index_dir: Option<PathBuf>,
    pub(crate) embedding_provider: Option<String>,
    pub(crate) embedding_model: Option<String>,
    pub(crate) fastembed_model_dir: Option<PathBuf>,
    pub(crate) mode: Option<crate::cli::RagRetrieveMode>,
    pub(crate) limit: Option<std::num::NonZeroUsize>,
    pub(crate) max_token_budget: Option<std::num::NonZeroUsize>,
}
