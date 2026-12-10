use super::{Link, Project, RelationKind, inventory_with_rules};
use anyhow::{Context, Result, ensure};
use serde::Serialize;
use std::path::{Path, PathBuf};

#[derive(Serialize)]
pub struct ProjectLink<'a> {
    pub source: &'a str,
    pub target: &'a str,
    pub kind: &'static str,
    pub source_line: Option<usize>,
    pub evidence_path: Option<&'a str>,
    pub evidence_line: Option<usize>,
    pub evidence: Option<&'a str>,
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
        self.section_location(path, section, org_search)
            .map(|location| location.line)
    }

    pub fn section_location(
        &self,
        path: &str,
        section: &str,
        org_search: bool,
    ) -> Option<super::SectionLocation> {
        self.resolve_document_section(
            self.document(path)?,
            &super::percent_decode_url_path(section),
            org_search,
        )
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
                evidence_path: relation.evidence.as_ref().map(|value| value.path.as_str()),
                evidence_line: relation.evidence.as_ref().map(|value| value.line),
                evidence: relation.evidence.as_ref().map(|value| value.text.as_str()),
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
}

fn pdf_marker_target(line: &str) -> Option<&str> {
    let marker = line.trim().strip_prefix("[[")?;
    marker
        .starts_with("pdf:")
        .then_some(marker.strip_suffix("]]")?)?
        .split(['[', ']'])
        .next()
}
