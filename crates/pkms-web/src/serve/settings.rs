use anyhow::{Context, Result};
use serde::Deserialize;
use serde_json::{Map, Value};
use std::fs::{self, File};
use std::io::ErrorKind;
use std::path::PathBuf;

pub struct GraphSettings {
    pub path: PathBuf,
    pub import_browser: bool,
}

#[derive(Deserialize)]
pub(super) struct SettingsUpdate {
    #[serde(default)]
    pub initialize: bool,
    pub preferences: Map<String, Value>,
}

impl GraphSettings {
    pub(super) fn read(&self) -> Result<Option<Map<String, Value>>> {
        match fs::read(&self.path) {
            Ok(content) => Ok(Some(serde_json::from_slice(&content)?)),
            Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub(super) fn save(&self, update: SettingsUpdate) -> Result<Map<String, Value>> {
        let directory = self
            .path
            .parent()
            .context("Graph settings path has no parent")?;
        fs::create_dir_all(directory)?;
        let lock = File::options()
            .write(true)
            .create(true)
            .truncate(false)
            .open(self.path.with_extension("lock"))?;
        lock.lock()?;
        let saved = self.read()?;
        if update.initialize && (saved.is_some() || !self.import_browser) {
            return Ok(saved.unwrap_or_default());
        }
        let mut saved = saved.unwrap_or_default();
        for (key, value) in update.preferences {
            match (saved.get_mut(&key), value) {
                (Some(Value::Object(current)), Value::Object(delta)) => current.extend(delta),
                (_, value) => {
                    saved.insert(key, value);
                }
            }
        }
        let mut temporary = tempfile::NamedTempFile::new_in(directory)?;
        serde_json::to_writer(temporary.as_file_mut(), &saved)?;
        temporary.persist(&self.path)?;
        Ok(saved)
    }
}
