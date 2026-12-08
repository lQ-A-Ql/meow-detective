use thiserror::Error;

/// Unified error type for entity-resolution operations.
#[derive(Debug, Error)]
pub enum EntityResolutionError {
    #[error("database error: {0}")]
    Db(#[from] persistence_sqlite::DbError),
    #[error("serialization error: {0}")]
    Json(#[from] serde_json::Error),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("{0}")]
    Other(String),
}

impl From<rusqlite::Error> for EntityResolutionError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Db(persistence_sqlite::DbError::from(error))
    }
}

impl domain::error::ServiceErrorCategory for EntityResolutionError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Db(_) => domain::error::ErrorCategory::Io,
            Self::Json(_) => domain::error::ErrorCategory::Parser,
            Self::InvalidInput(_) => domain::error::ErrorCategory::Validation,
            Self::Other(_) => domain::error::ErrorCategory::Internal,
        }
    }
}
