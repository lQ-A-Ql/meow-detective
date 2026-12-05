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
    Projection(transport::CommandError),
    #[error("{0}")]
    Other(String),
}

impl From<transport::CommandError> for StagingError {
    fn from(error: transport::CommandError) -> Self {
        Self::Projection(error)
    }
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

impl transport::ServiceErrorCategory for StagingError {
    fn category(&self) -> transport::ErrorCategory {
        match self {
            Self::Io(error) if error.kind() == std::io::ErrorKind::TimedOut => {
                transport::ErrorCategory::Timeout
            }
            Self::Io(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                transport::ErrorCategory::Cancelled
            }
            Self::Db(_) | Self::Io(_) => transport::ErrorCategory::Io,
            Self::Persistence(error) => match error.category() {
                persistence_sqlite::DbErrorCategory::Timeout => transport::ErrorCategory::Timeout,
                persistence_sqlite::DbErrorCategory::Cancelled => {
                    transport::ErrorCategory::Cancelled
                }
                persistence_sqlite::DbErrorCategory::Io => transport::ErrorCategory::Io,
                persistence_sqlite::DbErrorCategory::Internal => transport::ErrorCategory::Internal,
            },
            Self::Json(_) => transport::ErrorCategory::Parser,
            Self::MergeConflict(_) | Self::InvalidState(_) => transport::ErrorCategory::Validation,
            Self::Cancelled => transport::ErrorCategory::Cancelled,
            Self::Projection(error) => match error.category.as_str() {
                "timeout" => transport::ErrorCategory::Timeout,
                "cancelled" => transport::ErrorCategory::Cancelled,
                _ => transport::ErrorCategory::Internal,
            },
            Self::Other(_) => transport::ErrorCategory::Internal,
        }
    }
}
