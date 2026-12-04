//! Public RAG index facade over the private SQLite implementation.

use crate::embeddings::EmbeddingProvider;
use crate::models::{
    IngestSummary, RetrievalRecord, RetrieveRequest, RetrieveResponse, SearchResult,
    StatusResponse, TagRecommendation, TagRecommendationRequest,
};
use anyhow::Result;
use pkms_org::ScopeFilter;
use std::path::{Path, PathBuf};

pub(crate) mod sqlite;

#[derive(Debug, Clone)]
pub struct RagIndex {
    db_path: PathBuf,
}

pub struct RagReadSnapshot {
    connection: rusqlite::Connection,
    path: PathBuf,
}

pub struct IndexedNote {
    pub id: String,
    pub path: String,
    pub content_hash: String,
}

impl RagReadSnapshot {
    /// Read an existing index without creating it or changing its schema.
    pub fn open(path: PathBuf) -> Result<Self> {
        let connection = sqlite::connect_read_only(&path)?;
        connection.execute_batch("BEGIN DEFERRED")?;
        Ok(Self { connection, path })
    }

    pub fn status(&self) -> Result<StatusResponse> {
        sqlite::status(&self.connection, &self.path)
    }

    pub fn notes(&self) -> Result<Vec<IndexedNote>> {
        let mut stmt = self
            .connection
            .prepare("SELECT note_id, path, content_hash FROM notes")?;
        let rows = stmt.query_map([], |row| {
            Ok(IndexedNote {
                id: row.get(0)?,
                path: row.get(1)?,
                content_hash: row.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn search(
        &self,
        query: &str,
        limit: usize,
        matches: &dyn Fn(&SearchResult) -> bool,
    ) -> Result<Vec<SearchResult>> {
        sqlite::search_filtered(&self.connection, query, limit, Some(matches))
    }

    pub fn retrieve(
        &self,
        request: &RetrieveRequest,
        provider: &dyn EmbeddingProvider,
        matches: &dyn Fn(&SearchResult) -> bool,
    ) -> Result<Vec<crate::RetrieveResult>> {
        crate::retrieve::retrieve_filtered(&self.connection, request, provider, Some(matches))
    }
}

impl RagIndex {
    pub fn open(db_path: impl Into<PathBuf>) -> Result<Self> {
        let index = Self {
            db_path: db_path.into(),
        };
        sqlite::connect(&index.db_path)?;
        Ok(index)
    }

    pub fn remove_files(db_path: impl AsRef<Path>) -> Result<()> {
        sqlite::remove_index_files(db_path)
    }

    pub fn status(&self) -> Result<StatusResponse> {
        let connection = sqlite::connect(&self.db_path)?;
        sqlite::status(&connection, &self.db_path)
    }

    pub fn status_with_source(
        &self,
        root: impl AsRef<Path>,
        ignore_patterns: &[String],
    ) -> Result<StatusResponse> {
        let source = crate::org_export::inspect_org_source_with_ignore(root, ignore_patterns)?;
        self.status_with_inventory(source)
    }

    pub(crate) fn status_with_inventory(
        &self,
        source: crate::org_export::OrgSourceInventory,
    ) -> Result<StatusResponse> {
        let connection = sqlite::connect(&self.db_path)?;
        let mut status = sqlite::status(&connection, &self.db_path)?;
        let indexed_hashes = sqlite::indexed_note_hashes(&connection)?;
        let indexed_notes = source
            .note_ids
            .iter()
            .filter(|id| indexed_hashes.contains_key(*id))
            .count() as u64;
        let changed_notes = source
            .note_hashes
            .iter()
            .filter(|(id, hash)| {
                indexed_hashes
                    .get(*id)
                    .is_some_and(|indexed| indexed != *hash)
            })
            .count() as u64;
        status.source = Some(crate::models::SourceStatus {
            root: source.root,
            discovered_files: source.discovered_files,
            indexable_notes: source.note_ids.len() as u64,
            indexed_notes,
            empty_notes: source.empty_notes,
            excluded_files: source.excluded_files,
            missing_notes: source.note_ids.len() as u64 - indexed_notes,
            changed_notes,
            orphaned_index_notes: indexed_hashes.len() as u64 - indexed_notes,
        });
        Ok(status)
    }

    pub fn ingest(
        &self,
        records: &[RetrievalRecord],
        embedding_provider: &dyn EmbeddingProvider,
        full_rebuild: bool,
    ) -> Result<IngestSummary> {
        let mut connection = sqlite::connect(&self.db_path)?;
        sqlite::ingest_records(&mut connection, records, embedding_provider, full_rebuild)
    }

    pub(crate) fn ingest_with_embedding_max_body_chars(
        &self,
        records: &[RetrievalRecord],
        embedding_provider: &dyn EmbeddingProvider,
        embedding_max_body_chars: usize,
    ) -> Result<IngestSummary> {
        let mut connection = sqlite::connect(&self.db_path)?;
        sqlite::ingest_records_with_progress(
            &mut connection,
            records,
            embedding_provider,
            true,
            embedding_max_body_chars,
            |_| {},
        )
    }

    pub fn search(&self, query: &str, limit: usize) -> Result<Vec<SearchResult>> {
        let connection = sqlite::connect(&self.db_path)?;
        sqlite::search(&connection, query, limit)
    }

    pub fn search_scoped(
        &self,
        query: &str,
        limit: usize,
        scope_filter: &ScopeFilter,
    ) -> Result<Vec<SearchResult>> {
        let connection = sqlite::connect(&self.db_path)?;
        sqlite::search_scoped(&connection, query, limit, Some(scope_filter))
    }

    pub fn retrieve(
        &self,
        request: &RetrieveRequest,
        embedding_provider: &dyn EmbeddingProvider,
    ) -> Result<RetrieveResponse> {
        let connection = sqlite::connect(&self.db_path)?;
        crate::retrieve::retrieve(&connection, request, embedding_provider)
    }

    pub fn retrieve_scoped(
        &self,
        request: &RetrieveRequest,
        embedding_provider: &dyn EmbeddingProvider,
        scope_filter: &ScopeFilter,
    ) -> Result<RetrieveResponse> {
        let connection = sqlite::connect(&self.db_path)?;
        crate::retrieve::retrieve_scoped(
            &connection,
            request,
            embedding_provider,
            Some(scope_filter),
        )
    }

    pub fn recommend_tags(
        &self,
        request: &TagRecommendationRequest,
        embedding_provider: &dyn EmbeddingProvider,
    ) -> Result<Vec<TagRecommendation>> {
        let connection = sqlite::connect(&self.db_path)?;
        ensure_recommendation_index(&connection, &self.db_path, embedding_provider)?;
        crate::tags::recommend_tags(&connection, request, embedding_provider)
    }

    pub fn recommend_tags_scoped(
        &self,
        request: &TagRecommendationRequest,
        embedding_provider: &dyn EmbeddingProvider,
        scope_filter: &ScopeFilter,
    ) -> Result<Vec<TagRecommendation>> {
        let connection = sqlite::connect(&self.db_path)?;
        ensure_recommendation_index(&connection, &self.db_path, embedding_provider)?;
        crate::tags::recommend_tags_scoped(
            &connection,
            request,
            embedding_provider,
            Some(scope_filter),
        )
    }

    pub fn path(&self) -> &Path {
        &self.db_path
    }
}

fn ensure_recommendation_index(
    connection: &rusqlite::Connection,
    db_path: &Path,
    embedding_provider: &dyn EmbeddingProvider,
) -> Result<()> {
    let status = sqlite::status(connection, db_path)?;
    anyhow::ensure!(
        status.notes > 0 && status.embeddings > 0,
        "RAG index has no embedded notes; run `pkms rag index` first"
    );
    let compatible_embeddings = sqlite::compatible_embedding_count(
        connection,
        embedding_provider.model_name(),
        embedding_provider.dimension(),
    )?;
    anyhow::ensure!(
        compatible_embeddings > 0,
        "RAG index does not contain compatible embeddings for model {} with dimension {}; run `pkms rag index` with the configured embedding provider",
        embedding_provider.model_name(),
        embedding_provider.dimension()
    );
    Ok(())
}
