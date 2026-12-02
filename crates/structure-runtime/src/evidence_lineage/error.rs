#[derive(Debug, thiserror::Error)]
pub enum LineagePublicationError {
    #[error(transparent)]
    Repository(#[from] persistence_sqlite::repositories::evidence_lineage_repo::LineageRepoError),
    #[error(transparent)]
    Run(#[from] persistence_sqlite::repositories::structure_run_repo::RunRepoError),
    #[error(transparent)]
    Model(#[from] domain::evidence_lineage::EvidenceLineageError),
    #[error(transparent)]
    Identity(#[from] domain::structure::CanonicalIdentityError),
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Receipt(
        #[from] persistence_sqlite::repositories::structure_receipt_repo::StructureReceiptError,
    ),
    #[error(transparent)]
    Storage(#[from] persistence_source::runtime::StorageRuntimeError),
    #[error(transparent)]
    AnalysisStorage(#[from] persistence_source::analysis_results::AnalysisResultError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Fjall(#[from] persistence_source::fjall::FjallStorageError),
    #[error(transparent)]
    Resource(#[from] source_kernel::resource_budget::ResourceError),
    #[error(transparent)]
    Trace(#[from] crate::structure_runtime::native_read_trace::NativeTraceError),
    #[error("lineage output does not match its successful native activity")]
    Binding,
}
