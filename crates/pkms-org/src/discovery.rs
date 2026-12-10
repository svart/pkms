use anyhow::Result;
use glob::{MatchOptions, Pattern};
use std::path::{Path, PathBuf};
use walkdir::WalkDir;

/// Basename globs and globs anchored to the root of the scan.
pub struct IgnorePatterns {
    basenames: Vec<Pattern>,
    paths: Vec<Pattern>,
}

impl IgnorePatterns {
    pub fn new(patterns: &[String]) -> Self {
        let mut basenames = Vec::new();
        let mut paths = Vec::new();
        for pattern in patterns {
            let compiled = Pattern::new(pattern.strip_prefix("./").unwrap_or(pattern));
            if let Ok(compiled) = compiled {
                if pattern.contains('/') {
                    paths.push(compiled);
                } else {
                    basenames.push(compiled);
                }
            }
        }
        Self { basenames, paths }
    }

    pub fn matches(&self, basename: &str, relative_path: &Path) -> bool {
        let options = MatchOptions {
            require_literal_separator: true,
            ..MatchOptions::new()
        };
        self.basenames
            .iter()
            .any(|pattern| pattern.matches(basename))
            || self
                .paths
                .iter()
                .any(|pattern| pattern.matches_path_with(relative_path, options))
    }
}

pub fn walk_org_files(root: &Path, ignore_patterns: &[String]) -> Result<Vec<PathBuf>> {
    let compiled_patterns = IgnorePatterns::new(ignore_patterns);
    let valid_ignore_pattern_count =
        compiled_patterns.basenames.len() + compiled_patterns.paths.len();

    let mut files = Vec::new();

    for entry in WalkDir::new(root)
        .follow_links(false)
        .into_iter()
        .filter_entry(move |e| {
            if e.depth() == 0 {
                return true;
            }
            let name = e.file_name().to_string_lossy();
            let relative = e.path().strip_prefix(root).unwrap_or(e.path());
            !name.starts_with('.') && !compiled_patterns.matches(&name, relative)
        })
    {
        let entry = entry?;
        if entry.file_type().is_file() && entry.path().extension().is_some_and(|e| e == "org") {
            files.push(entry.path().to_path_buf());
        }
    }

    files.sort();
    tracing::debug!(
        root = %root.display(),
        ignore_pattern_count = ignore_patterns.len(),
        valid_ignore_pattern_count,
        file_count = files.len(),
        "discovered org files"
    );
    Ok(files)
}

pub fn discover_files(root: &Path, ignore_patterns: &[String]) -> Result<Vec<PathBuf>> {
    let root = root
        .canonicalize()
        .map_err(|e| anyhow::anyhow!("Failed to resolve db root '{}': {}", root.display(), e))?;

    tracing::debug!(root = %root.display(), "starting file discovery");
    walk_org_files(&root, ignore_patterns)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn discovers_org_files_outside_the_relative_ignore_path() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path().canonicalize().unwrap();
        for path in ["features/ignored.org", "nested/features/retained.org"] {
            let path = root.join(path);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, "* Test heading\n").unwrap();
        }

        let paths = discover_files(&root, &["./features".to_string()]).unwrap();
        assert_eq!(paths, [root.join("nested/features/retained.org")]);
    }

    #[test]
    fn test_discover_files() {
        let dir = tempfile::tempdir().unwrap();
        let org_path = dir.path().join("note.org");
        fs::write(&org_path, "test").unwrap();
        fs::write(dir.path().join("ignored.bak"), "test").unwrap();

        let hidden = dir.path().join(".hidden");
        fs::create_dir(&hidden).unwrap();
        fs::write(hidden.join("secret.org"), "test").unwrap();

        let paths = discover_files(dir.path(), &["*.bak".to_string()]).unwrap();
        assert_eq!(
            paths.len(),
            1,
            "expected 1 org file, got {}: {:?}",
            paths.len(),
            paths
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
        );
        assert!(paths[0].ends_with("note.org"));
    }
}
