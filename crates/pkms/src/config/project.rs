use anyhow::{Context, Result};
use std::path::Path;
use std::path::PathBuf;

pub(crate) const PROJECT_CONFIG: &str = ".pkms.toml";

pub(crate) fn find_root(cwd: &Path) -> Option<&Path> {
    cwd.ancestors()
        .find(|root| root.join(PROJECT_CONFIG).is_file())
}

#[cfg(feature = "web")]
pub(crate) fn resolve_root(explicit: Option<&Path>, cwd: Option<&Path>) -> Result<PathBuf> {
    if let Some(path) = explicit {
        return Ok(path.to_owned());
    }
    let cwd = cwd.context("Cannot determine the current project directory")?;
    Ok(find_root(cwd).unwrap_or(cwd).to_owned())
}

#[derive(serde::Deserialize, Default)]
#[serde(deny_unknown_fields)]
pub(crate) struct ProjectConfig {
    pub(crate) new_notes_dir: Option<PathBuf>,
    pub(crate) daily_notes_dir: Option<PathBuf>,
    pub(crate) agenda: Option<super::AgendaConfig>,
    pub(crate) tasks: Option<super::TaskConfig>,
    pub(crate) columns: Option<super::ColumnsConfig>,
    pub(crate) ignore_patterns: Option<Vec<String>>,
    pub(crate) links: Option<super::workspace::Links>,
    #[cfg(feature = "rag")]
    #[serde(default)]
    pub(crate) rag: ProjectRagConfig,
    #[cfg(not(feature = "rag"))]
    #[serde(rename = "rag")]
    _rag: Option<toml::Value>,
}

impl ProjectConfig {
    pub(crate) fn apply(self, config: &mut super::ResolvedConfig) {
        config.new_notes_dir = self.new_notes_dir.or(config.new_notes_dir.take());
        config.daily_notes_dir = self.daily_notes_dir.or(config.daily_notes_dir.take());
        config.ignore_patterns = self.ignore_patterns.or(config.ignore_patterns.take());
        config.agenda = self.agenda.or(config.agenda.take());
        config.tasks = self.tasks.or(config.tasks.take());
        config.columns = self.columns.or(config.columns.take());
    }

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
