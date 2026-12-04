//! Local retrieval services and wire-contract types for pkms.

mod api;
mod chunking;
mod embeddings;
mod indexer;
#[cfg(feature = "fastembed")]
mod inference;
mod models;
mod ndjson;
mod org_export;
mod project;
mod retrieve;
mod schema;
mod storage;
mod tags;
mod web;

pub use api::{
    AppState, DEFAULT_RAG_DB, NoteViewer, NoteViewerMethod, NoteViewerRequest, NoteViewerResponse,
    RagServeOptions, RagServeStarted, router, serve, serve_with_note_viewer,
};
pub use chunking::content_hash as org_note_hash;
pub use embeddings::{
    DEFAULT_EMBEDDING_MAX_BODY_CHARS, DEFAULT_FASTEMBED_BATCH_SIZE, DEFAULT_FASTEMBED_MODEL,
    EmbeddingDevice, EmbeddingExecution, EmbeddingProvider, EmbeddingProviderConfig,
    OPENVINO_LINUX_PLUGIN, embedding_provider_config, provider_from_config,
};
pub use indexer::BackgroundIndexer;
pub use models::{
    ChunkRecord, DeleteEntityType, DeleteRecord, IndexPhase, IndexProgress, IndexStep,
    IngestSummary, LinkRecord, NoteRecord, RetrievalRecord, RetrieveMode, RetrieveRequest,
    RetrieveResponse, RetrieveResult, RetrieveWeights, SUPPORTED_SCHEMA_VERSION, ScoreBreakdown,
    SearchRequest, SearchResponse, SearchResult, SourceStatus, StatusResponse, TagRecommendation,
    TagRecommendationEvidence, TagRecommendationRequest, TagScope, TagSourceRange,
};
pub use ndjson::{NdjsonError, load_ndjson};
pub use project::{
    ProjectDocumentInput, ProjectHeadingInput, ProjectSource, project_note_hash, project_note_id,
};
pub use storage::{RagIndex, RagReadSnapshot};
pub use tags::tag_query_text;
