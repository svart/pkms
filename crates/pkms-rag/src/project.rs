//! Retrieval records from an already discovered project corpus.

use crate::chunking::content_hash;
use crate::{ChunkRecord, NoteRecord, SUPPORTED_SCHEMA_VERSION};
use anyhow::{Context, Result};

use pkms_db::project::{ProjectDocument, ProjectHeading};

pub fn project_note_id(path: &str) -> String {
    format!("project:{}", content_hash(path))
}

pub fn project_note_hash(title: &str, text: &str) -> String {
    content_hash(&format!("{title}\n{text}"))
}

pub(crate) fn pdf_marker(line: &str) -> Option<&str> {
    let line = line.trim();
    (line.starts_with("[[pdf:") && line.ends_with("]]")).then_some(line)
}

pub(crate) fn chunks(doc: &ProjectDocument<'_>, note: &NoteRecord) -> Result<Vec<ChunkRecord>> {
    const CHUNK_BYTES: usize = 3600;
    let mut result = Vec::new();
    let mut sections: Vec<&ProjectHeading<'_>> = Vec::new();
    let mut headings = doc.headings.iter().peekable();
    let mut page = None;
    let mut start = 1;
    let mut end = 0;
    let mut body = String::new();
    let mut flush = |body: &mut String,
                     start,
                     end,
                     sections: &[&ProjectHeading<'_>],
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
        let hash_input = serde_json::to_string(&(&note.title, &heading_path, body.as_str()))?;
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
            updated_at: note.updated_at,
            content_hash: content_hash(&hash_input),
        });
        Ok(())
    };
    for (index, line) in doc.text.lines().enumerate() {
        let number = index + 1;
        let heading = headings.next_if(|heading| heading.line == number);
        let page_marker = pdf_marker(line);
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
