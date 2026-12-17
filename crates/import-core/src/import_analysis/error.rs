use thiserror::Error;

/// Typed error for the import analysis pipeline.
#[derive(Debug, Error)]
pub enum ImportAnalysisError {
    /// Persistence-layer error from staging or main DB open operations.
    #[error("persistence error: {0}")]
    Persistence(#[from] persistence_sqlite::DbError),

    /// Shared source storage error while opening a native generation.
    #[error("source storage error: {0}")]
    Storage(#[from] persistence_source::runtime::StorageRuntimeError),

    /// Filesystem or thread-spawn I/O error.
    #[error("io error: {0}")]
    Io(#[from] std::io::Error),

    #[error("verified analysis evidence read failed: {0}")]
    Evidence(#[from] evidence_access::file_service::FileServiceError),

    /// Catch-all for channel send failures, thread join panics,
    /// cancellation, and other contextual errors.
    #[error("{0}")]
    Other(String),
}

impl domain::error::ServiceErrorCategory for ImportAnalysisError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Persistence(_) | Self::Storage(_) | Self::Io(_) | Self::Evidence(_) => {
                domain::error::ErrorCategory::Io
            }
            Self::Other(_) => domain::error::ErrorCategory::Internal,
        }
    }
}
