use thiserror::Error;

/// Typed error for the staging subsystem (partition DB lifecycle, merge operations).
#[derive(Debug, Error)]
pub enum StagingError {
    #[error("Database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("Staging persistence error: {0}")]
    Persistence(#[from] persistence_sqlite::DbError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("Merge conflict: {0}")]
    MergeConflict(String),
    #[error("Invalid staging state: {0}")]
    InvalidState(String),
    #[error("Staging merge cancelled")]
    Cancelled,
    #[error("{0}")]
    Projection(#[from] evidence_access::catalog_projection::CatalogProjectionError),
    #[error(transparent)]
    Storage(#[from] source_kernel::storage_runtime::StorageRuntimeError),
    #[error("{0}")]
    Other(String),
}

impl From<String> for StagingError {
    fn from(msg: String) -> Self {
        Self::Other(msg)
    }
}

impl From<&str> for StagingError {
    fn from(msg: &str) -> Self {
        Self::Other(msg.to_owned())
    }
}

impl domain::error::ServiceErrorCategory for StagingError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Io(error) if error.kind() == std::io::ErrorKind::TimedOut => {
                domain::error::ErrorCategory::Timeout
            }
            Self::Io(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                domain::error::ErrorCategory::Cancelled
            }
            Self::Db(_) | Self::Io(_) => domain::error::ErrorCategory::Io,
            Self::Persistence(error) => match error.category() {
                persistence_sqlite::DbErrorCategory::Timeout => {
                    domain::error::ErrorCategory::Timeout
                }
                persistence_sqlite::DbErrorCategory::Cancelled => {
                    domain::error::ErrorCategory::Cancelled
                }
                persistence_sqlite::DbErrorCategory::Io => domain::error::ErrorCategory::Io,
                persistence_sqlite::DbErrorCategory::Internal => {
                    domain::error::ErrorCategory::Internal
                }
            },
            Self::Json(_) => domain::error::ErrorCategory::Parser,
            Self::MergeConflict(_) | Self::InvalidState(_) => {
                domain::error::ErrorCategory::Validation
            }
            Self::Cancelled => domain::error::ErrorCategory::Cancelled,
            Self::Projection(error) => error.category(),
            Self::Storage(error) => {
                if let Some(resource) = source_kernel::resource_budget::ResourceError::find(error) {
                    return resource.category();
                }
                match error {
                    source_kernel::storage_runtime::StorageRuntimeError::Source(
                        persistence_source::fjall::FjallStorageError::Cancelled,
                    ) => domain::error::ErrorCategory::Cancelled,
                    _ => domain::error::ErrorCategory::Internal,
                }
            }
            Self::Other(_) => domain::error::ErrorCategory::Internal,
        }
    }
}
