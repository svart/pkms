use super::{Diagnostic, Document, Link, Project, RelationKind, inventory_with_rules, stable_id};
use anyhow::{Context, Result, ensure};
use pkms_org::link_check::LocalFileLinkChecker;
use serde::Serialize;
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

#[derive(Serialize)]
pub struct ProjectCheck {
    pub diagnostics: Vec<Diagnostic>,
    pub pdf_pages_checked: usize,
    pub pdfs_unchecked: Vec<String>,
}

#[derive(Serialize)]
pub struct ProjectSearchHit<'a> {
    pub path: &'a str,
    pub title: &'a str,
    pub line: usize,
    pub heading: Option<&'a str>,
    pub text: String,
    pub pdf: Option<ProjectPdfLocation<'a>>,
}

#[derive(Clone, Copy, Serialize)]
pub struct ProjectPdfLocation<'a> {
    pub path: &'a str,
    pub page: usize,
}

#[derive(Serialize)]
pub struct ProjectLink<'a> {
    pub source: &'a str,
    pub target: &'a str,
    pub kind: &'static str,
    pub source_line: Option<usize>,
    pub target_line: Option<usize>,
    pub evidence_path: Option<&'a str>,
    pub evidence_line: Option<usize>,
    pub evidence: Option<&'a str>,
    pub fragment: Option<&'a str>,
}

pub struct ProjectHeading<'a> {
    pub title: &'a str,
    pub level: usize,
    pub line: usize,
    pub anchor: Option<&'a str>,
}

pub struct ProjectDocument<'a> {
    pub path: &'a str,
    pub title: &'a str,
    pub text: &'a str,
    pub headings: Vec<ProjectHeading<'a>>,
}

impl Project {
    /// Load the same project corpus used by the viewer without opening a server.
    pub fn scan(root: &Path) -> Result<Self> {
        Self::scan_scoped(root, &[])
    }

    pub fn scan_scoped(root: &Path, prefixes: &[PathBuf]) -> Result<Self> {
        Self::scan_with_rules(root, prefixes, &[])
    }

    pub fn scan_with_rules(
        root: &Path,
        prefixes: &[PathBuf],
        ignore_patterns: &[String],
    ) -> Result<Self> {
        let root = root
            .canonicalize()
            .with_context(|| format!("Cannot open project {}", root.display()))?;
        ensure!(
            root.is_dir(),
            "Project root is not a directory: {}",
            root.display()
        );
        Self::load(
            &root,
            &inventory_with_rules(&root, prefixes, ignore_patterns)?,
        )
    }

    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn file_declarations(&self, path: &str) -> impl Iterator<Item = (&str, usize)> {
        self.document(path).into_iter().flat_map(|doc| {
            doc.declarations
                .iter()
                .map(|(target, line)| (target.as_str(), *line))
        })
    }

    pub fn asset_location(&self, path: &str, target: &str) -> Option<(&Path, Option<&str>)> {
        let Link::Asset { path, fragment } = self.document(path)?.links.get(target)? else {
            return None;
        };
        Some((path, fragment.as_deref()))
    }

    pub fn pdf_marker_location(&self, path: &str, marker: &str) -> Option<(&Path, usize)> {
        let target = pdf_marker_target(marker)?;
        let (asset, fragment) = self.asset_location(path, target)?;
        Some((asset, fragment?.strip_prefix("page=")?.parse().ok()?))
    }

    pub fn section_line(&self, path: &str, section: &str, org_search: bool) -> Option<usize> {
        self.document(path)?
            .resolve_section(&super::percent_decode_url_path(section), org_search)
    }

    pub fn headings(&self, path: &str) -> impl Iterator<Item = ProjectHeading<'_>> {
        self.document(path).into_iter().flat_map(|doc| {
            doc.sections.iter().map(|section| ProjectHeading {
                title: &section.title,
                level: section.level,
                line: section.line,
                anchor: section.anchor.as_deref(),
            })
        })
    }

    pub fn overlay_links(&self) -> impl Iterator<Item = ProjectLink<'_>> {
        self.relations
            .iter()
            .filter(|relation| relation.kind != RelationKind::Link)
            .map(|relation| ProjectLink {
                source: &relation.source,
                target: &relation.target,
                kind: match relation.kind {
                    RelationKind::Link => "link",
                    RelationKind::Citation => "citation",
                    RelationKind::Bibliography => "bibliography",
                },
                source_line: relation
                    .evidence
                    .as_ref()
                    .filter(|value| value.path == relation.source)
                    .map(|value| value.line),
                target_line: None,
                evidence_path: relation.evidence.as_ref().map(|value| value.path.as_str()),
                evidence_line: relation.evidence.as_ref().map(|value| value.line),
                evidence: relation.evidence.as_ref().map(|value| value.text.as_str()),
                fragment: None,
            })
    }

    pub fn corpus(&self) -> impl Iterator<Item = ProjectDocument<'_>> {
        self.documents.values().map(|doc| ProjectDocument {
            path: &doc.id,
            title: &doc.title,
            text: &doc.content,
            headings: doc
                .sections
                .iter()
                .map(|section| ProjectHeading {
                    title: &section.title,
                    level: section.level,
                    line: section.line,
                    anchor: section.anchor.as_deref(),
                })
                .collect(),
        })
    }

    pub fn check(&self, prefix: &Path) -> ProjectCheck {
        let prefix = prefix.strip_prefix(".").unwrap_or(prefix);
        let mut pages = BTreeMap::new();
        let checker = LocalFileLinkChecker::default();
        let mut report = ProjectCheck {
            diagnostics: self
                .diagnostics
                .iter()
                .filter(|item| Path::new(&item.source).starts_with(prefix))
                .cloned()
                .collect(),
            pdf_pages_checked: 0,
            pdfs_unchecked: Vec::new(),
        };
        for doc in self
            .documents
            .values()
            .filter(|doc| Path::new(&doc.id).starts_with(prefix))
        {
            for (target, line) in &doc.declarations {
                let Some(Link::Asset { path, fragment }) = doc.links.get(target) else {
                    continue;
                };
                if !path
                    .extension()
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("pdf"))
                {
                    continue;
                }
                let location = target.split_once("::").or_else(|| target.split_once('#'));
                if location.is_none() {
                    continue;
                }
                let diagnostic = |reason| Diagnostic {
                    line: Some(*line),
                    source: doc.id.clone(),
                    target: target.clone(),
                    reason,
                };
                let Some(page) = fragment
                    .as_deref()
                    .and_then(|value| value.strip_prefix("page="))
                    .and_then(|value| value.parse::<usize>().ok())
                else {
                    // Named PDF destinations are legal in Markdown. Check only page-like fragments.
                    if location.is_some_and(|(_, value)| {
                        target.contains("::") || value.starts_with("page=")
                    }) {
                        report.diagnostics.push(diagnostic("invalid PDF page"));
                    }
                    continue;
                };
                if let Some(count) = *pages
                    .entry(path)
                    .or_insert_with(|| checker.pdf_page_count(path))
                {
                    report.pdf_pages_checked += 1;
                    if page > count {
                        report
                            .diagnostics
                            .push(diagnostic("PDF page outside document"));
                    }
                }
            }
        }
        report
            .pdfs_unchecked
            .extend(pages.into_iter().filter_map(|(path, count)| {
                count
                    .is_none()
                    .then(|| stable_id(&self.root, path))
                    .flatten()
            }));
        report
    }

    /// Literal case-insensitive search with a bound on retained hits.
    pub fn search(&self, query: &str, prefix: &Path, limit: usize) -> Vec<ProjectSearchHit<'_>> {
        let query = query.to_lowercase();
        let prefix = prefix.strip_prefix(".").unwrap_or(prefix);
        let mut hits = Vec::new();
        let mut body_hits = Vec::new();
        for doc in self
            .documents
            .values()
            .filter(|doc| Path::new(&doc.id).starts_with(prefix))
        {
            if hits.len() == limit {
                break;
            }
            let title_match =
                doc.id.to_lowercase().contains(&query) || doc.title.to_lowercase().contains(&query);
            if title_match {
                hits.push(doc.hit(1, None, &doc.title, &query, None));
            }
            let mut headings = doc.sections.iter().peekable();
            let mut heading = None;
            let mut pdf = None;
            for (index, text) in doc.content.lines().enumerate() {
                let line = index + 1;
                if pdf_marker_target(text).is_some() {
                    pdf = self
                        .pdf_marker_location(&doc.id, text)
                        .and_then(|(path, page)| {
                            Some(ProjectPdfLocation {
                                path: path.strip_prefix(&self.root).ok()?.to_str()?,
                                page,
                            })
                        });
                }
                if let Some(section) = headings.next_if(|section| section.line == line) {
                    heading = Some(section.title.as_str());
                    if section.title.to_lowercase().contains(&query)
                        && hits.len() < limit
                        && !(title_match && line == 1 && section.title == doc.title)
                    {
                        hits.push(doc.hit(line, heading, text, &query, pdf));
                    }
                } else if body_hits.len() < limit && text.to_lowercase().contains(&query) {
                    body_hits.push(doc.hit(line, heading, text, &query, pdf));
                }
            }
        }
        hits.extend(body_hits.into_iter().take(limit.saturating_sub(hits.len())));
        hits
    }

    pub fn links(&self, path: &str, incoming: bool) -> Result<Vec<ProjectLink<'_>>> {
        let doc = if let Some(doc) = self.document(path) {
            doc
        } else {
            let title = path.to_lowercase();
            let mut matching = self
                .documents
                .values()
                .filter(|doc| doc.title.to_lowercase() == title);
            let doc = matching.next().with_context(|| format!(
                "Unknown project document: {path}. Run `pkms project search` and use the exact returned path."
            ))?;
            ensure!(
                matching.next().is_none(),
                "Ambiguous project title: {path}. Use a project-relative path."
            );
            doc
        };
        let mut links = Vec::new();
        for source in self.documents.values() {
            if !incoming && source.id != doc.id {
                continue;
            }
            for (target, line) in &source.declarations {
                match source.links.get(target) {
                    Some(Link::Document { id, line: dest }) if !incoming || id == &doc.id => {
                        links.push(ProjectLink {
                            source: &source.id,
                            target: id,
                            kind: "link",
                            source_line: Some(*line),
                            target_line: *dest,
                            evidence_path: None,
                            evidence_line: None,
                            evidence: None,
                            fragment: None,
                        });
                    }
                    Some(Link::Asset { path, fragment }) if !incoming => links.push(ProjectLink {
                        source: &source.id,
                        target: path.strip_prefix(&self.root)?.to_str().unwrap_or(target),
                        kind: "asset",
                        source_line: Some(*line),
                        target_line: None,
                        evidence_path: None,
                        evidence_line: None,
                        evidence: None,
                        fragment: fragment.as_deref(),
                    }),
                    _ => {}
                }
            }
        }
        links.extend(self.overlay_links().filter(|relation| {
            if incoming {
                relation.target == doc.id
            } else {
                relation.source == doc.id
            }
        }));
        Ok(links)
    }
}

fn pdf_marker_target(line: &str) -> Option<&str> {
    let marker = line.trim().strip_prefix("[[")?;
    marker
        .starts_with("pdf:")
        .then_some(marker.strip_suffix("]]")?)?
        .split(['[', ']'])
        .next()
}

impl Document {
    fn hit<'a>(
        &'a self,
        line: usize,
        heading: Option<&'a str>,
        text: &str,
        query: &str,
        pdf: Option<ProjectPdfLocation<'a>>,
    ) -> ProjectSearchHit<'a> {
        ProjectSearchHit {
            path: &self.id,
            title: &self.title,
            line,
            heading,
            text: search_excerpt(text, query),
            pdf,
        }
    }
}

fn search_excerpt(text: &str, query: &str) -> String {
    const LIMIT: usize = 360;
    let text = text.trim();
    if text.chars().count() <= LIMIT {
        return text.to_owned();
    }
    let folded = text.to_lowercase();
    let start = folded.find(query).map_or(0, |offset| {
        folded[..offset].chars().count().saturating_sub(LIMIT / 3)
    });
    text.chars().skip(start).take(LIMIT).collect()
}
