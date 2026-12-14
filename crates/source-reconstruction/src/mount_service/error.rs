use evidence_access::source_runtime::media::SourceMediaError;
use persistence_sqlite::DbError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum MountServiceError {
    #[error("mount block reader failed: {0}")]
    Block(#[from] evidence_block::BlockDeviceError),
    #[error("database error: {0}")]
    Database(#[from] DbError),
    #[error("source metadata could not be read: {0}")]
    SourceMetadata(#[from] std::io::Error),
    #[error("source identity changed: expected {expected} bytes, found {actual} bytes")]
    SourceIdentityMismatch { expected: u64, actual: u64 },
    #[error("source is not ready: {0}")]
    SourceNotReady(String),
    #[error("mount target was not found: {0}")]
    NotFound(String),
    #[error("partition cannot be mounted: {0}")]
    Unsupported(String),
    #[error("filesystem reader could not be opened: {0}")]
    Reader(String),
    #[error("mount catalog error: {0}")]
    Catalog(String),
}

impl From<SourceMediaError> for MountServiceError {
    fn from(error: SourceMediaError) -> Self {
        match error {
            SourceMediaError::Database(error) => Self::Database(error),
            SourceMediaError::Io(error) => Self::SourceMetadata(error),
            SourceMediaError::Reader(message) => Self::Reader(message),
        }
    }
}

impl domain::error::ServiceErrorCategory for MountServiceError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Block(_)
            | Self::Database(_)
            | Self::SourceMetadata(_)
            | Self::Reader(_)
            | Self::Catalog(_) => domain::error::ErrorCategory::Io,
            Self::SourceIdentityMismatch { .. } => domain::error::ErrorCategory::Security,
            Self::SourceNotReady(_) | Self::NotFound(_) => domain::error::ErrorCategory::Validation,
            Self::Unsupported(_) => domain::error::ErrorCategory::Unsupported,
        }
    }
}
