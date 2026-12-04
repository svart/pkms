use std::collections::{BTreeMap, BTreeSet};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::ops::Range;
use std::path::{Component, Path, PathBuf};

use anyhow::{Context, Result, ensure};
use pkms_org::{Link, OrgConfig};
use serde::Serialize;

use crate::project::{
    Format, Project, inventory_with_rules, local_link_path, percent_decode_url_path,
};

#[derive(Serialize)]
pub struct RepairReport {
    pub applied: bool,
    pub total_replacements: usize,
    pub replacements: Vec<Replacement>,
}

#[derive(Serialize)]
pub struct Replacement {
    pub path: PathBuf,
    pub line: usize,
    pub before: String,
    pub after: String,
}

struct Target {
    path: PathBuf,
    fragment: Option<String>,
}

pub(super) struct FileEdit {
    pub(super) path: PathBuf,
    pub(super) original: String,
    pub(super) updated: String,
}

pub fn execute(config: &OrgConfig, old: &str, new: &str, apply: bool) -> Result<RepairReport> {
    let root = config.db_root.canonicalize()?;
    let old = cli_target(&root, old)?;
    let new = cli_target(&root, new)?;
    let inventory = inventory_with_rules(&root, &[], &config.ignore_patterns)?;
    ensure!(
        new.path.is_file() && inventory.iter().any(|(path, _, _)| path == &new.path),
        "Replacement file must be visible inside the project"
    );
    let project = Project::load(&root, &inventory)?;
    if let Some(fragment) = &new.fragment {
        let path = new
            .path
            .strip_prefix(&root)?
            .to_str()
            .context("Unsupported replacement path")?;
        ensure!(
            project.section_line(path, fragment, false).is_some(),
            "Section '#{fragment}' was not found in {path}"
        );
    }

    let mut files = Vec::new();
    let mut replacements = Vec::new();
    for doc in project.documents.values() {
        let org = match doc.format {
            Format::Org => true,
            Format::Markdown => false,
            Format::Text => continue,
        };
        let mut edits = BTreeMap::<usize, (Range<usize>, String)>::new();
        for (target, range) in local_destinations(doc) {
            let Some(location) = local_link_path(&doc.path, org, &target) else {
                continue;
            };
            let fragment = location
                .fragment
                .filter(|value| !value.is_empty())
                .map(|value| percent_decode_url_path(value.trim_start_matches('#')));
            if fragment != old.fragment
                || normalize_inside(&root, &location.path).as_ref() != Some(&old.path)
            {
                continue;
            }
            ensure_owned(&root, &location.path)?;
            let range = range.with_context(|| {
                format!(
                    "Cannot identify the exact destination bytes of '{target}' in {}",
                    doc.path.display()
                )
            })?;
            let parent = doc
                .path
                .parent()
                .context("Document has no parent directory")?;
            let relative = relative_path(parent, &new.path)?;
            let mut after = if org && target.starts_with("pdf:") {
                format!("pdf:{}", encode_path(&relative))
            } else if org && target.starts_with("file:") {
                format!("file:{}", encode_path(&relative))
            } else if org && !relative.starts_with("..") {
                format!("./{}", encode_path(&relative))
            } else {
                encode_path(&relative)
            };
            if let Some(fragment) = &new.fragment {
                after.push_str(if org { "::#" } else { "#" });
                after.push_str(&encode_path(fragment));
            }
            if doc.content[range.clone()] != after {
                edits.insert(range.start, (range, after));
            }
        }
        if edits.is_empty() {
            continue;
        }
        ensure_owned(&root, &doc.path)?;
        let mut updated = doc.content.clone();
        let mut last_start = updated.len();
        for (range, after) in edits.into_values().rev() {
            ensure!(
                range.end <= last_start,
                "Overlapping destination spans in {}",
                doc.path.display()
            );
            last_start = range.start;
            replacements.push(Replacement {
                path: doc.path.clone(),
                line: doc.content.as_bytes()[..range.start]
                    .iter()
                    .filter(|byte| **byte == b'\n')
                    .count()
                    + 1,
                before: doc.content[range.clone()].to_owned(),
                after: after.clone(),
            });
            updated.replace_range(range, &after);
        }
        files.push(FileEdit {
            path: doc.path.clone(),
            original: doc.content.clone(),
            updated,
        });
    }
    replacements.sort_by(|a, b| (&a.path, a.line).cmp(&(&b.path, b.line)));
    if apply {
        apply_edits(&root, &files, None)?;
    }
    Ok(RepairReport {
        applied: apply,
        total_replacements: replacements.len(),
        replacements,
    })
}

pub(super) fn local_destinations(
    doc: &crate::project::Document,
) -> Vec<(String, Option<Range<usize>>)> {
    if doc.format == Format::Text {
        return Vec::new();
    }
    if doc.format == Format::Org {
        pkms_org::parser::parse_link_destinations(&doc.content)
            .into_iter()
            .filter(|item| matches!(item.link, Link::File(_)))
            .map(|item| {
                let range = item.destination;
                (doc.content[range.clone()].to_owned(), Some(range))
            })
            .collect()
    } else {
        pkms_md::links::destinations(&doc.content)
            .into_iter()
            .map(|item| (item.target, item.destination))
            .collect()
    }
}

fn cli_target(root: &Path, value: &str) -> Result<Target> {
    let (path, fragment) = value
        .split_once('#')
        .map_or((value, None), |(path, fragment)| (path, Some(fragment)));
    let path = Path::new(path);
    ensure!(
        !path.as_os_str().is_empty()
            && path
                .components()
                .all(|part| matches!(part, Component::Normal(_) | Component::CurDir)),
        "Use an owning-project-relative path with an optional #section"
    );
    let path = root.join(path.components().collect::<PathBuf>());
    ensure_owned(root, &path)?;
    Ok(Target {
        path,
        fragment: fragment
            .filter(|value| !value.is_empty())
            .map(percent_decode_url_path),
    })
}

fn normalize_inside(root: &Path, path: &Path) -> Option<PathBuf> {
    let mut result = root.to_path_buf();
    for component in path.strip_prefix(root).ok()?.components() {
        match component {
            Component::Normal(value) => result.push(value),
            Component::CurDir => {}
            Component::ParentDir if result != root => {
                result.pop();
            }
            _ => return None,
        }
    }
    Some(result)
}

pub(super) fn ensure_owned(root: &Path, path: &Path) -> Result<()> {
    let mut next = root.to_path_buf();
    let relative = path
        .strip_prefix(root)
        .context("Write path is outside the owning project")?;
    for component in relative.components() {
        match component {
            Component::Normal(component) => next.push(component),
            Component::CurDir => continue,
            Component::ParentDir if next != root => {
                next.pop();
                continue;
            }
            _ => anyhow::bail!("Unsafe path {}", path.display()),
        }
        match next.symlink_metadata() {
            Ok(metadata) => ensure!(
                !metadata.is_symlink(),
                "Symbolic link in repair target {}",
                next.display()
            ),
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

pub(super) fn relative_path(from: &Path, to: &Path) -> Result<String> {
    let common = from
        .components()
        .zip(to.components())
        .take_while(|(a, b)| a == b)
        .count();
    let mut parts = vec![".."; from.components().skip(common).count()];
    for part in to.components().skip(common) {
        parts.push(
            part.as_os_str()
                .to_str()
                .context("Unsupported destination path encoding")?,
        );
    }
    Ok(parts.join("/"))
}

pub(super) fn encode_path(path: &str) -> String {
    use std::fmt::Write as _;
    let mut escaped = String::new();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~' | b'/') {
            escaped.push(char::from(byte));
        } else {
            let _ = write!(escaped, "%{byte:02X}");
        }
    }
    escaped
}

pub(super) fn apply_edits(
    root: &Path,
    edits: &[FileEdit],
    new_file: Option<(&Path, &str)>,
) -> Result<()> {
    let mut staged = Vec::new();
    let mut files = Vec::<File>::new();
    let mut identities = BTreeSet::new();
    for edit in edits {
        ensure_owned(root, &edit.path)?;
        let mut source = OpenOptions::new().read(true).write(true).open(&edit.path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt;
            let metadata = source.metadata()?;
            ensure!(
                identities.insert((metadata.dev(), metadata.ino())),
                "Multiple repair paths refer to the same file"
            );
        }
        #[cfg(not(unix))]
        identities.insert(edit.path.clone());
        source.lock()?;
        let mut current = String::new();
        source.read_to_string(&mut current)?;
        ensure!(
            current == edit.original,
            "{} changed during link repair",
            edit.path.display()
        );
        let parent = edit
            .path
            .parent()
            .context("Document has no parent directory")?;
        let mut tempfile = tempfile::NamedTempFile::new_in(parent)?;
        tempfile
            .as_file()
            .set_permissions(source.metadata()?.permissions())?;
        tempfile.write_all(edit.updated.as_bytes())?;
        tempfile.as_file().sync_all()?;
        staged.push(tempfile);
        files.push(source);
    }
    for edit in edits {
        ensure_owned(root, &edit.path)?;
        ensure!(
            std::fs::read_to_string(&edit.path)? == edit.original,
            "{} changed during link repair",
            edit.path.display()
        );
    }
    if let Some((path, content)) = new_file {
        ensure_owned(root, path)?;
        let parent = path
            .parent()
            .context("New document has no parent directory")?;
        let mut staged = tempfile::NamedTempFile::new_in(parent)?;
        staged.write_all(content.as_bytes())?;
        staged.as_file().sync_all()?;
        staged
            .persist_noclobber(path)
            .with_context(|| format!("Cannot create {}", path.display()))?;
    }
    for (tempfile, edit) in staged.into_iter().zip(edits) {
        tempfile
            .persist(&edit.path)
            .with_context(|| format!("Cannot publish repair for {}", edit.path.display()))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{FileEdit, apply_edits};

    #[test]
    fn preflight_stale_file_prevents_other_repairs() {
        let temp = tempfile::tempdir().unwrap();
        let root = temp.path().canonicalize().unwrap();
        let first = root.join("first.md");
        let later = root.join("later.md");
        std::fs::write(&first, "original").unwrap();
        std::fs::write(&later, "changed").unwrap();
        let edits = [
            FileEdit {
                path: first.clone(),
                original: "original".to_owned(),
                updated: "repaired".to_owned(),
            },
            FileEdit {
                path: later.clone(),
                original: "original".to_owned(),
                updated: "repaired".to_owned(),
            },
        ];
        assert!(apply_edits(&root, &edits, None).is_err());
        assert_eq!(std::fs::read_to_string(first).unwrap(), "original");
        assert_eq!(std::fs::read_to_string(later).unwrap(), "changed");
    }
}
