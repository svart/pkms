use std::collections::{BTreeMap, BTreeSet};
use std::ops::Range;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, ensure};
use pkms_md::links::{Destination, destinations};
use serde::Serialize;

use super::fix_link::{
    FileEdit, apply_edits, encode_path, ensure_owned, local_destinations, relative_path,
};
use crate::NoteCreationConfig;
use crate::project::{Document, Format, Project, local_link_candidate, percent_decode_url_path};

#[derive(Serialize)]
pub struct ExtractReport {
    pub source: PathBuf,
    pub target: PathBuf,
    pub title: String,
    pub anchor: String,
    pub files_to_update: Vec<PathBuf>,
    pub blockers: Vec<PathBuf>,
    pub applied: bool,
}

pub struct LinkedRoot {
    pub root: PathBuf,
    pub ignore_patterns: Vec<String>,
}

pub fn execute(
    config: &NoteCreationConfig,
    selector: &str,
    name: Option<&str>,
    linked: &[LinkedRoot],
    apply: bool,
) -> Result<ExtractReport> {
    let (path, anchor) = selector
        .rsplit_once('#')
        .context("Use a Markdown path followed by #section")?;
    let root = config.org.db_root.canonicalize()?;
    let project = Project::scan_with_rules(&root, &[], &config.org.ignore_patterns)?;
    let source = project
        .document(path)
        .filter(|doc| doc.format == Format::Markdown)
        .context("Select a visible Markdown document in the owning project")?;
    ensure_owned(&root, &root.join(path))?;
    let line = source
        .resolve_section(&percent_decode_url_path(anchor), false)
        .context("Missing or ambiguous Markdown section")?;
    let headings = md_headings(&source.content);
    let spans = pkms_md::edit::heading_ranges(&source.content);
    ensure!(
        spans.len() == headings.len(),
        "Extraction requires headings outside Markdown containers"
    );
    let start = headings
        .iter()
        .position(|heading| heading.line_number == line)
        .context("Selection is not a Markdown heading")?;
    let selected = &headings[start];
    let end = headings[start + 1..]
        .iter()
        .position(|heading| heading.level <= selected.level)
        .map_or(headings.len(), |index| start + index + 1);
    let body = spans[start].end
        ..spans
            .get(end)
            .map_or(source.content.len(), |span| span.start);
    ensure!(
        !source.content[body.clone()].trim().is_empty(),
        "Selected section has no content"
    );
    let title = name.unwrap_or(&selected.title).trim();
    let header =
        pkms_md::edit::heading(title, 1).context("Provide a non-empty, single-line title")?;
    let directory = root.join(
        config
            .new_notes_dir
            .strip_prefix(&config.org.db_root)
            .context("New notes directory must be inside the owning project")?,
    );
    let target = directory.join(format!("{}.md", super::new::title_to_slug(title)));
    ensure_owned(&root, &target)?;
    ensure!(
        matches!(target.symlink_metadata(), Err(err) if err.kind() == std::io::ErrorKind::NotFound),
        "Extraction destination already exists: {}",
        target.display()
    );

    let mut original = Fragment::new(String::new());
    original.copy(&source.content, 0..body.start);
    let pointer = destination_text(&source.path, &target, None, false)?;
    original
        .text
        .push_str(&format!("\n\n[Read the extracted section]({pointer})\n\n"));
    original.copy(&source.content, body.end..source.content.len());
    let mut extracted = Fragment::new(format!("{header}\n\n"));
    extracted.copy(&source.content, body.clone());

    let new_headings = md_headings(&extracted.text);
    let kept_headings = md_headings(&original.text);
    ensure!(
        new_headings.len() == end - start
            && kept_headings.len() == headings.len() - (end - start - 1),
        "Extraction would change the Markdown heading structure"
    );
    let new_anchors = pkms_md::anchors(&new_headings);
    let kept_anchors = pkms_md::anchors(&kept_headings);
    let old_anchors = pkms_md::anchors(&headings);
    let mut targets = BTreeMap::new();
    for (index, heading) in headings.iter().enumerate() {
        let (path, anchor) = if (start..end).contains(&index) {
            (&target, &new_anchors[index - start])
        } else {
            let at = index - if index < start { 0 } else { end - start - 1 };
            if old_anchors[index] == kept_anchors[at]
                && kept_headings[at].line_number == heading.line_number
            {
                continue;
            }
            (&source.path, &kept_anchors[at])
        };
        targets.insert(heading.line_number, (path.as_path(), anchor.as_str()));
    }
    let old_links = destinations(&source.content);
    for (fragment, path) in [(&mut original, &source.path), (&mut extracted, &target)] {
        fragment.rewrite(source, path, &old_links, &targets)?;
    }

    let mut edits = vec![FileEdit {
        path: source.path.clone(),
        original: source.content.clone(),
        updated: original.text,
    }];
    for doc in project
        .documents
        .values()
        .filter(|doc| doc.path != source.path)
    {
        if let Some(updated) = incoming(doc, source, &targets)? {
            edits.push(FileEdit {
                path: doc.path.clone(),
                original: doc.content.clone(),
                updated,
            });
        }
    }
    let mut blockers = BTreeSet::new();
    for entry in linked {
        let project = Project::scan_with_rules(&entry.root, &[], &entry.ignore_patterns)?;
        for doc in project.documents.values() {
            if incoming(doc, source, &targets)?.is_some() {
                blockers.insert(doc.path.clone());
            }
        }
    }
    let blockers: Vec<_> = blockers.into_iter().collect();
    if apply {
        ensure!(
            blockers.is_empty(),
            "Extraction requires edits in linked projects: {}",
            blockers
                .iter()
                .map(|path| path.display().to_string())
                .collect::<Vec<_>>()
                .join(", ")
        );
        std::fs::create_dir_all(&directory)?;
        edits.sort_by(|a, b| a.path.cmp(&b.path));
        apply_edits(&root, &edits, Some((&target, &extracted.text)))?;
    }
    Ok(ExtractReport {
        source: source.path.clone(),
        target,
        title: title.to_owned(),
        anchor: new_anchors[0].clone(),
        files_to_update: edits.into_iter().map(|edit| edit.path).collect(),
        blockers,
        applied: apply,
    })
}

fn md_headings(content: &str) -> Vec<pkms_md::MarkdownHeading> {
    pkms_md::scan(content, pkms_md::Mode::Project, |_, _, _| {})
}

type Targets<'a> = BTreeMap<usize, (&'a Path, &'a str)>;

fn retarget<'a>(
    source: &Document,
    targets: &'a Targets<'_>,
    file: &Path,
    fragment: Option<&str>,
    org_search: bool,
) -> Option<(&'a Path, &'a str)> {
    if file != source.path {
        return None;
    }
    let fragment = percent_decode_url_path(fragment?);
    let line = source.resolve_section(&fragment, org_search)?;
    targets.get(&line).copied()
}

fn destination_text(from: &Path, to: &Path, fragment: Option<&str>, org: bool) -> Result<String> {
    let mut text = if !org && from == to && fragment.is_some() {
        String::new()
    } else {
        encode_path(&relative_path(
            from.parent().context("Document has no parent directory")?,
            to,
        )?)
    };
    if let Some(fragment) = fragment {
        text.push_str(if org { "::#" } else { "#" });
        text.push_str(&encode_path(fragment));
    }
    Ok(text)
}

fn incoming(doc: &Document, source: &Document, targets: &Targets<'_>) -> Result<Option<String>> {
    let org = doc.format == Format::Org;
    let mut edits = BTreeMap::new();
    for (target, span) in local_destinations(doc) {
        let Ok(Some(location)) = local_link_candidate(&doc.path, org, &target) else {
            continue;
        };
        let Some((path, anchor)) = retarget(
            source,
            targets,
            &location.path,
            location.fragment,
            location.org_search,
        ) else {
            continue;
        };
        if path == source.path
            && location.fragment.is_some_and(|fragment| {
                percent_decode_url_path(fragment.trim_start_matches('#')) == anchor
            })
        {
            continue;
        }
        let mut after = destination_text(&doc.path, path, Some(anchor), org)?;
        if org {
            after.insert_str(0, "file:");
        }
        let span = span.with_context(|| {
            format!(
                "Cannot safely rewrite link '{target}' in {}",
                doc.path.display()
            )
        })?;
        if doc.content[span.clone()] != after {
            edits.insert(span.start, (span, after));
        }
    }
    if edits.is_empty() {
        return Ok(None);
    }
    let mut text = doc.content.clone();
    replace(&mut text, edits)?;
    Ok(Some(text))
}

struct Fragment {
    text: String,
    copies: Vec<(Range<usize>, usize)>,
}

impl Fragment {
    fn new(text: String) -> Self {
        Self {
            text,
            copies: Vec::new(),
        }
    }

    fn copy(&mut self, source: &str, range: Range<usize>) {
        self.copies.push((range.clone(), self.text.len()));
        self.text.push_str(&source[range]);
    }

    fn location(&self, span: &Range<usize>) -> Option<Range<usize>> {
        self.copies
            .iter()
            .find(|(range, _)| range.start <= span.start && range.end >= span.end)
            .map(|(range, offset)| {
                offset + (span.start - range.start)..offset + (span.end - range.start)
            })
    }

    fn rewrite(
        &mut self,
        source: &Document,
        path: &Path,
        links: &[Destination],
        targets: &Targets<'_>,
    ) -> Result<()> {
        let mut edits = BTreeMap::new();
        for link in links {
            // Appended definitions have no occurrences of their own.
            if self.location(&link.occurrence).is_none() {
                continue;
            }
            if let Some(definition) = &link.definition
                && self.location(definition).is_none()
            {
                self.text.push_str("\n\n");
                self.copy(&source.content, definition.clone());
                self.text.push('\n');
            }
            let candidate = local_link_candidate(&source.path, false, &link.target);
            let Some(after) = (match candidate {
                Ok(Some(location)) => {
                    let mapped =
                        retarget(source, targets, &location.path, location.fragment, false);
                    if let Some((destination, anchor)) = mapped {
                        Some(destination_text(path, destination, Some(anchor), false)?)
                    } else if path != source.path {
                        let mut after = destination_text(path, &location.path, None, false)?;
                        if let Some(fragment) = location.fragment {
                            after.push('#');
                            after.push_str(fragment);
                        }
                        Some(after)
                    } else {
                        None
                    }
                }
                Err(reason) if path != source.path => {
                    anyhow::bail!("Cannot rebase '{}': {reason}", link.target)
                }
                _ => None,
            }) else {
                continue;
            };
            let span = link
                .destination
                .as_ref()
                .and_then(|span| self.location(span))
                .with_context(|| format!("Cannot safely rewrite link '{}'", link.target))?;
            if self.text[span.clone()] != after {
                edits.insert(span.start, (span, after));
            }
        }
        replace(&mut self.text, edits)?;
        Ok(())
    }
}

fn replace(text: &mut String, edits: BTreeMap<usize, (Range<usize>, String)>) -> Result<()> {
    let mut boundary = text.len();
    for (span, after) in edits.into_values().rev() {
        ensure!(span.end <= boundary, "Overlapping Markdown link edits");
        boundary = span.start;
        text.replace_range(span, &after);
    }
    Ok(())
}
