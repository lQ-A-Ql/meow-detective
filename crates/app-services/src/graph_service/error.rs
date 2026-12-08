use thiserror::Error;

#[derive(Debug, Error)]
pub enum GraphServiceError {
    #[error("database error: {0}")]
    Db(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Storage(#[from] persistence_source::runtime::StorageRuntimeError),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error(transparent)]
    Provenance(#[from] domain::graph::GraphProvenanceError),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("case graph projection cancelled")]
    Cancelled,
    #[error("{0}")]
    Other(String),
}

impl From<rusqlite::Error> for GraphServiceError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Db(persistence_sqlite::DbError::from(error))
    }
}

impl From<source_kernel::source_db::ReadySourceError> for GraphServiceError {
    fn from(error: source_kernel::source_db::ReadySourceError) -> Self {
        match error {
            source_kernel::source_db::ReadySourceError::Db(error) => Self::Db(error),
            source_kernel::source_db::ReadySourceError::NotFound { .. } => {
                Self::NotFound(error.to_string())
            }
            source_kernel::source_db::ReadySourceError::NotReady { .. } => {
                Self::InvalidInput(error.to_string())
            }
            source_kernel::source_db::ReadySourceError::UnsupportedPlatform { .. } => {
                Self::Unsupported(error.to_string())
            }
        }
    }
}

impl domain::error::ServiceErrorCategory for GraphServiceError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Storage(persistence_source::runtime::StorageRuntimeError::SourceNotReady(_)) => {
                domain::error::ErrorCategory::Validation
            }
            Self::Db(_) | Self::Storage(_) => domain::error::ErrorCategory::Io,
            Self::Json(_) | Self::Provenance(_) => domain::error::ErrorCategory::Parser,
            Self::NotFound(_) | Self::InvalidInput(_) => domain::error::ErrorCategory::Validation,
            Self::Unsupported(_) => domain::error::ErrorCategory::Unsupported,
            Self::Cancelled => domain::error::ErrorCategory::Cancelled,
            Self::Other(_) => domain::error::ErrorCategory::Internal,
        }
    }
}
