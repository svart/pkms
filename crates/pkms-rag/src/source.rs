use std::{collections::HashMap, fs, path::Path, time::UNIX_EPOCH};

use anyhow::{Context, Result};
use pkms_db::project::{Format, Project};
use pkms_org::ParsedNote;

use crate::{
    chunking::{ChunkNoteInput, chunk_note, clean_list},
    models::{NoteRecord, RetrievalRecord, SUPPORTED_SCHEMA_VERSION},
    project::{chunks, project_note_hash, project_note_id},
    storage::IndexedNote,
};

#[cfg(test)]
pub fn export_org_notes(root: impl AsRef<Path>) -> Result<Vec<RetrievalRecord>> {
    export_source_with_ignore(root, &[])
}

pub fn export_source_with_ignore(
    root: impl AsRef<Path>,
    ignore_patterns: &[String],
) -> Result<Vec<RetrievalRecord>> {
    Ok(scan_source(root, ignore_patterns, ScanPurpose::Export)?.records)
}

#[derive(Debug, Clone)]
pub(crate) struct SourceInventory {
    pub root: String,
    pub discovered_files: u64,
    pub notes: HashMap<String, IndexedNote>,
    pub empty_notes: u64,
    pub excluded_files: u64,
}

pub(crate) fn inspect_source_with_ignore(
    root: impl AsRef<Path>,
    ignore_patterns: &[String],
    count_empty: bool,
) -> Result<SourceInventory> {
    let purpose = if count_empty {
        ScanPurpose::Status
    } else {
        ScanPurpose::Freshness
    };
    Ok(scan_source(root, ignore_patterns, purpose)?.inventory)
}

struct SourceExport {
    records: Vec<RetrievalRecord>,
    inventory: SourceInventory,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum ScanPurpose {
    Export,
    Status,
    Freshness,
}

fn scan_source(
    root: impl AsRef<Path>,
    ignore_patterns: &[String],
    purpose: ScanPurpose,
) -> Result<SourceExport> {
    let project = Project::scan_with_rules(root.as_ref(), &[], ignore_patterns)?;
    let root = project.root();
    let mut records = Vec::new();
    let mut notes = HashMap::new();
    let mut empty_notes = 0;
    let mut excluded_files = 0;
    let mut discovered_files = 0;
    for doc in project.corpus() {
        let path = root.join(doc.path);
        let org = project
            .document(doc.path)
            .filter(|entry| entry.format == Format::Org)
            .map(|_| pkms_org::parser::parse_note(doc.text));
        let indexed = IndexedNote::from_document(doc.path, doc.title, doc.text, org.as_ref());
        discovered_files += 1;
        if notes.contains_key(&indexed.id) {
            excluded_files += 1;
            continue;
        }
        let note_id = indexed.id.clone();
        let note_hash = indexed.content_hash.clone();
        notes.insert(indexed.id.clone(), indexed);
        if purpose == ScanPurpose::Freshness {
            continue;
        }
        let title = doc.title.trim();
        let aliases = org
            .as_ref()
            .map_or_else(Vec::new, |note| clean_list(note.aliases.clone()));
        let tags = org
            .as_ref()
            .map_or_else(Vec::new, |note| clean_list(note.filetags.clone()));
        let updated_at = if purpose == ScanPurpose::Export {
            modified_unix_seconds(&path)?
        } else {
            0
        };
        let note = NoteRecord {
            schema_version: SUPPORTED_SCHEMA_VERSION,
            note_id,
            path: doc.path.to_owned(),
            title: title.to_owned(),
            aliases,
            tags,
            updated_at,
            content_hash: note_hash,
        };

        let chunks = if let Some(parsed) = &org {
            chunk_note(ChunkNoteInput {
                note_id: &note.note_id,
                path: &note.path,
                title,
                aliases: &note.aliases,
                tags: &note.tags,
                updated_at,
                parsed,
                raw_content: doc.text,
            })?
        } else {
            chunks(&doc, &note)?
        };
        if chunks.is_empty() {
            empty_notes += 1;
        }
        if purpose == ScanPurpose::Export {
            records.push(RetrievalRecord::Note(note));
            records.extend(chunks.into_iter().map(RetrievalRecord::Chunk));
        }
    }

    Ok(SourceExport {
        records,
        inventory: SourceInventory {
            root: display_path(root),
            discovered_files,
            notes,
            empty_notes,
            excluded_files,
        },
    })
}

fn modified_unix_seconds(path: &Path) -> Result<i64> {
    let modified = fs::metadata(path)
        .with_context(|| format!("failed to stat document {}", display_path(path)))?
        .modified()
        .with_context(|| format!("failed to read modified time for {}", display_path(path)))?;
    let duration = modified.duration_since(UNIX_EPOCH).unwrap_or_default();
    i64::try_from(duration.as_secs()).context("file modified time exceeds i64 seconds")
}

impl IndexedNote {
    pub fn from_document(path: &str, title: &str, text: &str, org: Option<&ParsedNote>) -> Self {
        Self {
            id: source_note_id(path, org),
            path: path.to_owned(),
            content_hash: project_note_hash(title.trim(), text),
        }
    }
}

pub fn source_note_id(path: &str, org: Option<&ParsedNote>) -> String {
    org.and_then(|note| note.uuids.first())
        .map_or_else(|| project_note_id(path), ToString::to_string)
}

fn display_path(path: &Path) -> String {
    path.to_string_lossy().into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn org_export_matches_simple_python_parity_fixture() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        fs::write(
            tempdir.path().join("semantic-search.org"),
            "\
#+title: Semantic Search Notes
#+filetags: :pkms:rag:
:PROPERTIES:
:ID: bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb
:END:
* Retrieval workflow
Use [[id:cccccccc-cccc-4ccc-cccc-cccccccccccc][linked context]] for semantic PKMS search.
",
        )
        .expect("note writes");

        let records = export_org_notes(tempdir.path()).expect("notes export");

        assert_eq!(records.len(), 2);
        let RetrievalRecord::Note(note) = &records[0] else {
            panic!("first record is note");
        };
        assert_eq!(note.note_id, "bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb");
        assert_eq!(note.path, "semantic-search.org");
        assert_eq!(note.title, "Semantic Search Notes");
        assert_eq!(note.tags, vec!["pkms", "rag"]);
        assert!(note.content_hash.starts_with("sha256:"));

        let RetrievalRecord::Chunk(chunk) = &records[1] else {
            panic!("second record is chunk");
        };
        assert_eq!(chunk.path, "semantic-search.org");
        assert_eq!(chunk.heading_path, vec!["Retrieval workflow"]);
        assert_eq!(chunk.start_line, 6);
        assert_eq!(chunk.end_line, 7);
        assert_eq!(
            chunk.outgoing_ids,
            vec!["cccccccc-cccc-4ccc-cccc-cccccccccccc"]
        );
        assert!(chunk.body.contains("semantic PKMS search"));
        assert!(!chunk.body.contains(":PROPERTIES:"));
        assert!(!chunk.body.contains("#+title:"));
    }

    #[test]
    fn org_export_uses_path_identity_without_note_level_id() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        fs::write(
            tempdir.path().join("missing-id.org"),
            "\
#+title: Missing ID
* Heading
Text.
",
        )
        .expect("note writes");

        let records = export_org_notes(tempdir.path()).expect("notes export");

        let RetrievalRecord::Note(note) = &records[0] else {
            panic!("first record is note");
        };
        assert_eq!(note.note_id, project_note_id("missing-id.org"));
        assert_eq!(records.len(), 2);
    }

    #[test]
    fn org_export_uses_aliases_and_file_stem_fallback_title() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        fs::create_dir(tempdir.path().join("topics")).expect("dir creates");
        fs::write(
            tempdir.path().join("topics").join("fallback-title.org"),
            "\
:PROPERTIES:
:ID: bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb
:ROAM_ALIASES: \"Semantic Search\" RAG
:END:
* Heading
Text.
",
        )
        .expect("note writes");

        let records = export_org_notes(tempdir.path()).expect("notes export");

        let RetrievalRecord::Note(note) = &records[0] else {
            panic!("first record is note");
        };
        assert_eq!(note.path, "topics/fallback-title.org");
        assert_eq!(note.title, "fallback-title");
        assert_eq!(note.aliases, vec!["RAG", "Semantic Search"]);
    }

    #[test]
    fn org_export_respects_ignore_patterns() {
        let tempdir = tempfile::tempdir().expect("tempdir");
        fs::write(
            tempdir.path().join("keep.org"),
            "\
:PROPERTIES:
:ID: bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb
:END:
* Keep
",
        )
        .expect("note writes");
        fs::write(
            tempdir.path().join("skip.org"),
            "\
:PROPERTIES:
:ID: cccccccc-cccc-4ccc-cccc-cccccccccccc
:END:
* Skip
",
        )
        .expect("note writes");

        let records = export_source_with_ignore(tempdir.path(), &["skip.org".to_string()])
            .expect("notes export");

        let note_ids = records
            .iter()
            .filter_map(|record| match record {
                RetrievalRecord::Note(note) => Some(note.note_id.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(note_ids, vec!["bbbbbbbb-bbbb-4bbb-bbbb-bbbbbbbbbbbb"]);
    }
}
