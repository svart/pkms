//! Retrieval records from an already discovered project corpus.

use crate::chunking::content_hash;
use crate::org_export::OrgSourceInventory;
use crate::{
    ChunkRecord, EmbeddingProvider, IngestSummary, NoteRecord, RagIndex, RetrievalRecord,
    SUPPORTED_SCHEMA_VERSION, StatusResponse,
};
use anyhow::{Context, Result};
use std::collections::{HashMap, HashSet};
use std::path::Path;

pub struct ProjectHeadingInput<'a> {
    pub title: &'a str,
    pub level: usize,
    pub line: usize,
}

pub struct ProjectDocumentInput<'a> {
    pub path: &'a str,
    pub title: &'a str,
    pub text: &'a str,
    pub headings: Vec<ProjectHeadingInput<'a>>,
}

pub struct ProjectSource<'a> {
    pub root: &'a Path,
    pub documents: Vec<ProjectDocumentInput<'a>>,
}

impl ProjectSource<'_> {
    pub fn status(&self, index: &RagIndex) -> Result<StatusResponse> {
        let notes: Vec<_> = self.documents.iter().map(note_record).collect();
        let note_ids: HashSet<_> = notes.iter().map(|note| note.note_id.clone()).collect();
        let note_hashes: HashMap<_, _> = notes
            .into_iter()
            .map(|note| (note.note_id, note.content_hash))
            .collect();
        index.status_with_inventory(OrgSourceInventory {
            root: self.root.display().to_string(),
            discovered_files: self.documents.len() as u64,
            note_ids,
            note_hashes,
            empty_notes: self
                .documents
                .iter()
                .filter(|doc| doc.text.trim().is_empty())
                .count() as u64,
            excluded_files: 0,
        })
    }

    pub fn index(
        &self,
        index: &RagIndex,
        provider: &dyn EmbeddingProvider,
    ) -> Result<IngestSummary> {
        self.index_with_embedding_max_body_chars(
            index,
            provider,
            crate::DEFAULT_EMBEDDING_MAX_BODY_CHARS,
        )
    }

    pub fn index_with_embedding_max_body_chars(
        &self,
        index: &RagIndex,
        provider: &dyn EmbeddingProvider,
        embedding_max_body_chars: usize,
    ) -> Result<IngestSummary> {
        let mut records = Vec::new();
        for doc in &self.documents {
            let note = note_record(doc);
            let chunks = chunks(doc, &note, provider.model_name())?;
            records.push(RetrievalRecord::Note(note));
            records.extend(chunks.into_iter().map(RetrievalRecord::Chunk));
        }
        index.ingest_with_embedding_max_body_chars(&records, provider, embedding_max_body_chars)
    }
}

fn note_record(doc: &ProjectDocumentInput<'_>) -> NoteRecord {
    NoteRecord {
        schema_version: SUPPORTED_SCHEMA_VERSION,
        note_id: project_note_id(doc.path),
        path: doc.path.to_owned(),
        title: doc.title.to_owned(),
        aliases: Vec::new(),
        tags: Vec::new(),
        // Project freshness is based on content, including overlay titles.
        updated_at: 0,
        content_hash: project_note_hash(doc.title, doc.text),
    }
}

pub fn project_note_id(path: &str) -> String {
    format!("project:{}", content_hash(path))
}

pub fn project_note_hash(title: &str, text: &str) -> String {
    content_hash(&format!("{title}\n{text}"))
}

fn chunks(
    doc: &ProjectDocumentInput<'_>,
    note: &NoteRecord,
    model: &str,
) -> Result<Vec<ChunkRecord>> {
    const CHUNK_BYTES: usize = 3600;
    let mut result = Vec::new();
    let mut sections: Vec<&ProjectHeadingInput<'_>> = Vec::new();
    let mut headings = doc.headings.iter().peekable();
    let mut page = None;
    let mut start = 1;
    let mut end = 0;
    let mut body = String::new();
    let mut flush = |body: &mut String,
                     start,
                     end,
                     sections: &[&ProjectHeadingInput<'_>],
                     page: Option<&str>|
     -> Result<()> {
        if body.trim().is_empty() {
            body.clear();
            return Ok(());
        }
        let heading_path: Vec<_> = sections
            .iter()
            .map(|heading| heading.title.to_owned())
            .chain(page.map(str::to_owned))
            .collect();
        let heading_level = sections.last().map_or(0, |heading| heading.level);
        let hash_input =
            serde_json::to_string(&(model, &note.title, &heading_path, body.as_str()))?;
        result.push(ChunkRecord {
            schema_version: SUPPORTED_SCHEMA_VERSION,
            chunk_id: format!("{}:{start}", note.note_id),
            note_id: note.note_id.clone(),
            path: note.path.clone(),
            title: note.title.clone(),
            aliases: Vec::new(),
            tags: Vec::new(),
            heading_path,
            heading_level: u32::try_from(heading_level)
                .context("project heading level exceeds u32")?,
            body: std::mem::take(body),
            start_line: u32::try_from(start).context("project chunk start exceeds u32")?,
            end_line: u32::try_from(end).context("project chunk end exceeds u32")?,
            outgoing_ids: Vec::new(),
            updated_at: 0,
            content_hash: content_hash(&hash_input),
        });
        Ok(())
    };
    for (index, line) in doc.text.lines().enumerate() {
        let number = index + 1;
        let heading = headings.next_if(|heading| heading.line == number);
        let marker = line.trim();
        let page_marker =
            (marker.starts_with("[[pdf:") && marker.ends_with("]]")).then_some(marker);
        if heading.is_some() || page_marker.is_some() || body.len() + line.len() > CHUNK_BYTES {
            flush(&mut body, start, end, &sections, page)?;
        }
        if let Some(heading) = heading {
            sections.truncate(sections.partition_point(|parent| parent.level < heading.level));
            sections.push(heading);
        }
        if let Some(marker) = page_marker {
            page = Some(marker);
        }
        if body.is_empty() {
            if line.trim().is_empty() {
                continue;
            }
            start = number;
        }
        end = number;
        body.push_str(line);
        body.push('\n');
    }
    flush(&mut body, start, end, &sections, page)?;
    Ok(result)
}
