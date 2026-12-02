#[derive(Debug, thiserror::Error)]
pub enum NativeTraceError {
    #[error("native read trace does not match its immutable record")]
    Binding,
    #[error("native read trace does not cover the verification request")]
    Coverage,
    #[error("native read trace contains an invalid operation")]
    Operation,
    #[error("native read trace lock is poisoned")]
    Lock,
    #[error(transparent)]
    Source(#[from] persistence_source::analysis_results::AnalysisResultError),
    #[error(transparent)]
    Storage(#[from] persistence_source::runtime::StorageRuntimeError),
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Fjall(#[from] persistence_source::fjall::FjallStorageError),
    #[error(transparent)]
    Identity(#[from] domain::structure::CanonicalIdentityError),
    #[error(transparent)]
    Model(#[from] domain::structure::NativeReadTraceError),
    #[error(transparent)]
    Resource(#[from] source_kernel::resource_budget::ResourceError),
    #[error(transparent)]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Io(#[from] std::io::Error),
}

impl NativeTraceError {
    pub(crate) fn into_io(self) -> std::io::Error {
        match self {
            Self::Io(error) => error,
            Self::Resource(error) => error.into_io(),
            error => std::io::Error::other(error),
        }
    }
}
