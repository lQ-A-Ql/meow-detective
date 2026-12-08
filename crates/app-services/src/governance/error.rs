#[derive(Debug, thiserror::Error)]
pub enum GovernanceError {
    #[error("database operation failed: {0}")]
    Database(#[from] rusqlite::Error),
    #[error("failed to parse governance fact source: {0}")]
    Parse(#[from] serde_json::Error),
    #[error("invalid input: {0}")]
    Validation(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("internal governance error: {0}")]
    Internal(String),
}

impl From<persistence_sqlite::DbError> for GovernanceError {
    fn from(err: persistence_sqlite::DbError) -> Self {
        match err {
            persistence_sqlite::DbError::Sqlite(e) => GovernanceError::Database(e),
            _ => GovernanceError::Internal(err.to_string()),
        }
    }
}

impl From<crate::correlation::CorrelationError> for GovernanceError {
    fn from(error: crate::correlation::CorrelationError) -> Self {
        match error {
            crate::correlation::CorrelationError::Db(error) => error.into(),
            crate::correlation::CorrelationError::Json(error) => Self::Parse(error),
            crate::correlation::CorrelationError::InvalidInput(message) => {
                Self::Validation(message)
            }
            crate::correlation::CorrelationError::Unsupported(message) => {
                Self::Unsupported(message)
            }
            crate::correlation::CorrelationError::Other(message) => Self::Internal(message),
            crate::correlation::CorrelationError::Cancelled => {
                Self::Internal("Correlation projection cancelled".to_string())
            }
        }
    }
}

impl domain::error::ServiceErrorCategory for GovernanceError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Database(_) => domain::error::ErrorCategory::Io,
            Self::Parse(_) => domain::error::ErrorCategory::Parser,
            Self::Validation(_) => domain::error::ErrorCategory::Validation,
            Self::Unsupported(_) => domain::error::ErrorCategory::Unsupported,
            Self::Internal(_) => domain::error::ErrorCategory::Internal,
        }
    }
}
