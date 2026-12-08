#[derive(Debug, thiserror::Error)]
pub enum CorrelationError {
    #[error("database error: {0}")]
    Db(#[from] persistence_sqlite::DbError),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("correlation projection cancelled")]
    Cancelled,
    #[error("{0}")]
    Other(String),
}

impl From<rusqlite::Error> for CorrelationError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Db(persistence_sqlite::DbError::from(error))
    }
}

impl domain::error::ServiceErrorCategory for CorrelationError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Db(persistence_sqlite::DbError::SourceRevisionChanged) => {
                domain::error::ErrorCategory::Validation
            }
            Self::Db(_) => domain::error::ErrorCategory::Io,
            Self::Json(_) => domain::error::ErrorCategory::Parser,
            Self::InvalidInput(_) => domain::error::ErrorCategory::Validation,
            Self::Unsupported(_) => domain::error::ErrorCategory::Unsupported,
            Self::Cancelled => domain::error::ErrorCategory::Cancelled,
            Self::Other(_) => domain::error::ErrorCategory::Internal,
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self {
            Self::Db(persistence_sqlite::DbError::SourceRevisionChanged) => {
                Some("EVIDENCE_BINDING_CHANGED")
            }
            _ => None,
        }
    }
}

impl From<source_kernel::source_db::ReadySourceError> for CorrelationError {
    fn from(error: source_kernel::source_db::ReadySourceError) -> Self {
        match error {
            source_kernel::source_db::ReadySourceError::Db(error) => Self::Db(error),
            source_kernel::source_db::ReadySourceError::UnsupportedPlatform { .. } => {
                Self::Unsupported(error.to_string())
            }
            source_kernel::source_db::ReadySourceError::NotFound { .. }
            | source_kernel::source_db::ReadySourceError::NotReady { .. } => {
                Self::InvalidInput(error.to_string())
            }
        }
    }
}
