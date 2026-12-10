pub use crate::graph::file_link_line_spec_exists;
use crate::graph::{file_link_target_exists_with_home, resolve_file_link_path_with_home};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LinkCheckKind {
    File,
    Attachment,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum LinkCheckBackend {
    Local,
    Ssh,
}

impl LinkCheckBackend {
    pub fn as_str(self) -> &'static str {
        match self {
            LinkCheckBackend::Local => "local",
            LinkCheckBackend::Ssh => "ssh",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkSource {
    pub uuid: String,
    pub title: String,
    pub path: PathBuf,
}

impl LinkSource {
    pub fn new(
        uuid: impl Into<String>,
        title: impl Into<String>,
        path: impl Into<PathBuf>,
    ) -> Self {
        Self {
            uuid: uuid.into(),
            title: title.into(),
            path: path.into(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkCheckTarget {
    pub kind: LinkCheckKind,
    pub path: String,
}

impl LinkCheckTarget {
    pub fn new(kind: LinkCheckKind, path: impl Into<String>) -> Self {
        Self {
            kind,
            path: path.into(),
        }
    }

    pub fn as_str(&self) -> &str {
        self.path.as_str()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LinkCheckJob {
    pub backend: LinkCheckBackend,
    pub source: LinkSource,
    pub target: LinkCheckTarget,
}

impl LinkCheckJob {
    pub fn new(
        kind: LinkCheckKind,
        backend: LinkCheckBackend,
        source: LinkSource,
        target: impl Into<String>,
    ) -> Self {
        Self {
            backend,
            source,
            target: LinkCheckTarget::new(kind, target),
        }
    }
}

pub fn sort_link_check_jobs(jobs: &mut [LinkCheckJob]) {
    jobs.sort_by(|a, b| job_sort_key(a).cmp(&job_sort_key(b)));
}

pub fn is_ssh_file_target(target: &str) -> bool {
    normalized_file_target(target).starts_with("/ssh:")
}

pub fn split_file_link_line_spec(target: &str) -> (&str, Option<&str>) {
    target
        .split_once("::")
        .map_or((target, None), |(path, line_spec)| (path, Some(line_spec)))
}

pub fn local_file_link_target_exists(target: &str, source_path: &Path, db_root: &Path) -> bool {
    local_file_link_target_exists_with_home(target, source_path, db_root, None)
}

pub fn local_file_link_target_exists_with_home(
    target: &str,
    source_path: &Path,
    db_root: &Path,
    home_dir: Option<&Path>,
) -> bool {
    LocalFileLinkChecker::default().target_exists(target, source_path, db_root, home_dir)
}

/// Share PDF metadata across file checks in a single invocation.
#[derive(Default)]
pub struct LocalFileLinkChecker {
    pdf_page_counts: Mutex<HashMap<PathBuf, Option<usize>>>,
}

impl LocalFileLinkChecker {
    pub fn target_exists(
        &self,
        target: &str,
        source_path: &Path,
        db_root: &Path,
        home_dir: Option<&Path>,
    ) -> bool {
        if let Some(pdf_target) = target.strip_prefix("pdf:") {
            return self.pdf_target_exists(pdf_target, source_path, db_root, home_dir);
        }
        is_ssh_file_target(target)
            || file_link_target_exists_with_home(target, source_path, db_root, home_dir)
    }

    fn pdf_target_exists(
        &self,
        target: &str,
        source_path: &Path,
        db_root: &Path,
        home_dir: Option<&Path>,
    ) -> bool {
        let (path, page_spec) = split_file_link_line_spec(target);
        if page_spec.is_none()
            && let Some((paths, _)) = path.split_once("@@")
        {
            return paths
                .split("%&%")
                .all(|path| self.pdf_target_exists(path, source_path, db_root, home_dir));
        }
        if is_ssh_file_target(path) {
            return true;
        }
        let path = resolve_file_link_path_with_home(path, source_path, db_root, home_dir);
        if !path.is_file() {
            return false;
        }

        let Some(page_spec) = page_spec.filter(|spec| !spec.is_empty()) else {
            return true;
        };
        let Some(page) = pdf_page_number(page_spec) else {
            return false;
        };
        self.pdf_page_count(&path).is_none_or(|count| page <= count)
    }

    /// Return the physical page count when Poppler can read it.
    pub fn pdf_page_count(&self, path: &Path) -> Option<usize> {
        let path = path.canonicalize().unwrap_or_else(|_| path.to_owned());
        *self
            .pdf_page_counts
            .lock()
            .expect("PDF page count cache poisoned")
            .entry(path)
            .or_insert_with_key(|path| pdf_page_count(path))
    }
}

/// Parse an Org PDF page locator, including optional position or search data.
pub fn pdf_page_number(page_spec: &str) -> Option<usize> {
    let page_end = ["++", ";;", "??"]
        .iter()
        .filter_map(|separator| page_spec.find(separator))
        .min()
        .unwrap_or(page_spec.len());
    let page_number = &page_spec[..page_end];
    if !page_number.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    page_number.parse::<usize>().ok().filter(|page| *page > 0)
}

fn pdf_page_count(path: &Path) -> Option<usize> {
    let output = Command::new("pdfinfo")
        .env("LC_ALL", "C")
        .arg(path)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .find_map(|line| line.strip_prefix("Pages:")?.trim().parse().ok())
}

fn normalized_file_target(target: &str) -> &str {
    target.strip_prefix("org:").unwrap_or(target)
}

fn job_sort_key(job: &LinkCheckJob) -> (LinkCheckKind, &str, &str, &Path, &str) {
    (
        job.target.kind,
        job.source.uuid.as_str(),
        job.source.title.as_str(),
        job.source.path.as_path(),
        job.target.as_str(),
    )
}
