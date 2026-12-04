//! Public RAG index facade over the private SQLite implementation.

use crate::embeddings::EmbeddingProvider;
use crate::models::{
    IngestSummary, RetrievalRecord, RetrieveRequest, RetrieveResponse, SUPPORTED_SCHEMA_VERSION,
    SearchResult, SourceStatus, StatusResponse, TagRecommendation, TagRecommendationRequest,
};
use anyhow::Result;
use pkms_org::ScopeFilter;
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

pub(crate) mod sqlite;

#[derive(Debug, Clone)]
pub struct RagIndex {
    db_path: PathBuf,
}

pub struct RagReadSnapshot {
    connection: rusqlite::Connection,
    path: PathBuf,
}

#[derive(Debug, Clone)]
pub struct IndexedNote {
    pub id: String,
    pub path: String,
    pub content_hash: String,
}

/// Compare identities, paths and content against one consistent index snapshot.
#[derive(Default)]
pub struct IndexFreshness {
    ready: HashMap<String, String>,
    pub missing: usize,
    pub changed: usize,
    pub outside: usize,
}

impl IndexFreshness {
    pub fn current(&self) -> usize {
        self.ready.len()
    }

    pub fn matches(&self, result: &SearchResult) -> bool {
        self.ready.get(&result.path) == Some(&result.uuid)
    }
}

impl RagReadSnapshot {
    /// Read an existing index without creating it or changing its schema.
    pub fn open(path: PathBuf) -> Result<Self> {
        let connection = sqlite::connect_read_only(&path)?;
        connection.execute_batch("BEGIN DEFERRED")?;
        Ok(Self { connection, path })
    }

    pub fn open_existing(path: &Path) -> Result<Option<Self>> {
        path.try_exists()?
            .then(|| Self::open(path.to_owned()))
            .transpose()
    }

    pub fn read<T: Default>(
        path: &Path,
        source: Option<(&Path, &[String])>,
        select: impl FnOnce(&Self, Option<&IndexFreshness>) -> Result<T>,
    ) -> Result<T> {
        let Some(snapshot) = Self::open_existing(path)? else {
            return Ok(T::default());
        };
        let freshness = source
            .map(|(root, ignore)| snapshot.project_freshness(root, ignore))
            .transpose()?
            .flatten();
        select(&snapshot, freshness.as_ref())
    }

    pub fn project_status(
        path: &Path,
        source: Option<(&Path, &[String])>,
    ) -> Result<StatusResponse> {
        let snapshot = Self::open_existing(path)?;
        let mut status = match &snapshot {
            Some(snapshot) => snapshot.status()?,
            None => StatusResponse {
                schema_version: SUPPORTED_SCHEMA_VERSION,
                db_path: path.to_string_lossy().into_owned(),
                ..StatusResponse::default()
            },
        };
        if let Some((root, ignore_patterns)) = source {
            let source = crate::source::inspect_source_with_ignore(root, ignore_patterns, true)?;
            let indexable = source.notes.len();
            let freshness = match &snapshot {
                Some(snapshot) => snapshot.freshness(root, source.notes.into_values())?,
                None => IndexFreshness {
                    missing: indexable,
                    ..IndexFreshness::default()
                },
            };
            status.source = Some(SourceStatus {
                root: source.root,
                discovered_files: source.discovered_files,
                indexable_notes: indexable as u64,
                indexed_notes: (indexable - freshness.missing) as u64,
                empty_notes: source.empty_notes,
                excluded_files: source.excluded_files,
                missing_notes: freshness.missing as u64,
                changed_notes: freshness.changed as u64,
                orphaned_index_notes: freshness.outside as u64,
            });
        }
        Ok(status)
    }

    /// Direct NDJSON indexes have no owning project and are read as provided.
    pub fn project_freshness(
        &self,
        root: &Path,
        ignore_patterns: &[String],
    ) -> Result<Option<IndexFreshness>> {
        if sqlite::project_owner(&self.connection)?.is_none() {
            anyhow::ensure!(
                sqlite::metadata(&self.connection, "ndjson")?.is_some(),
                "RAG index has no source metadata. Run `pkms rag index --force-rebuild`."
            );
            return Ok(None);
        }
        let source = crate::source::inspect_source_with_ignore(root, ignore_patterns, false)?;
        Ok(Some(self.freshness(root, source.notes.into_values())?))
    }

    pub fn freshness(
        &self,
        root: &Path,
        notes: impl IntoIterator<Item = IndexedNote>,
    ) -> Result<IndexFreshness> {
        let root = root.canonicalize()?;
        if let Some(owner) = sqlite::project_owner(&self.connection)? {
            anyhow::ensure!(
                owner == root,
                "RAG index belongs to project {}",
                owner.display()
            );
        }
        let mut current = HashMap::new();
        for note in notes {
            current.entry(note.id.clone()).or_insert(note);
        }
        let mut freshness = IndexFreshness {
            missing: current.len(),
            ..IndexFreshness::default()
        };
        for row in self.notes()? {
            let path = Path::new(&row.path);
            let relative = path.strip_prefix(&root).unwrap_or(path);
            let Some(note) = current
                .get(&row.id)
                .filter(|note| Path::new(&note.path) == relative)
            else {
                freshness.outside += 1;
                continue;
            };
            freshness.missing -= 1;
            if row.content_hash == note.content_hash {
                freshness.ready.insert(row.path, row.id);
            } else {
                freshness.changed += 1;
            }
        }
        Ok(freshness)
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

    pub fn status(&self) -> Result<StatusResponse> {
        let connection = sqlite::connect(&self.db_path)?;
        sqlite::status(&connection, &self.db_path)
    }

    pub fn status_with_source(
        &self,
        root: impl AsRef<Path>,
        ignore_patterns: &[String],
    ) -> Result<StatusResponse> {
        RagReadSnapshot::project_status(&self.db_path, Some((root.as_ref(), ignore_patterns)))
    }

    pub fn ingest(
        &self,
        records: &[RetrievalRecord],
        embedding_provider: &dyn EmbeddingProvider,
        full_rebuild: bool,
    ) -> Result<IngestSummary> {
        let _lock = sqlite::index_write_lock(&self.db_path)?;
        sqlite::check_write_owner(&self.db_path, None, false)?;
        let mut connection = sqlite::connect(&self.db_path)?;
        sqlite::ingest_records(&mut connection, records, embedding_provider, full_rebuild)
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
