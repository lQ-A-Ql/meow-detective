#[derive(Debug, thiserror::Error)]
pub enum LineagePublicationError {
    #[error(transparent)]
    Repository(#[from] persistence_sqlite::repositories::LineageRepoError),
    #[error(transparent)]
    Run(#[from] persistence_sqlite::repositories::RunRepoError),
    #[error(transparent)]
    Model(#[from] domain::evidence_lineage::EvidenceLineageError),
    #[error(transparent)]
    Identity(#[from] domain::structure::CanonicalIdentityError),
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Receipt(#[from] persistence_sqlite::repositories::StructureReceiptError),
    #[error(transparent)]
    Storage(#[from] persistence_source::runtime::StorageRuntimeError),
    #[error(transparent)]
    AnalysisStorage(#[from] persistence_source::analysis_results::AnalysisResultError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error("{0}")]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Fjall(#[from] persistence_source::store::StorageError),
    #[error("{0}")]
    Resource(#[from] source_kernel::resources::ResourceError),
    #[error(transparent)]
    Trace(#[from] crate::structure_runtime::native_read_trace::NativeTraceError),
    #[error("lineage output does not match its successful native activity")]
    Binding,
    #[error("archive publication cannot continue from a partial SQLite checkpoint")]
    ArchiveProgressConflict,
    #[error("investigation requires the canonical lineage archive registration")]
    ArchiveRegistrationMissing,
    #[error("lineage page prefetch worker panicked")]
    PrefetchPanicked,
    #[error("lineage page prefetch has not completed")]
    PrefetchPending,
}
