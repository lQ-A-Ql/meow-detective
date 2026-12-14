use evidence_access::source_runtime::media::SourceMediaError;
use persistence_sqlite::DbError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum EmulationPlanError {
    #[error("emulation preflight failed: {0}")]
    Preflight(std::sync::Arc<EmulationPlanError>),
    #[error("OS identity could not be read: {0}")]
    OsRelease(#[from] artifacts_linux::LinuxArtifactError),
    #[error("emulation parent view failed: {0}")]
    DerivedVolume(#[from] evidence_emulation::EmulationError),
    #[error("emulation block reader failed: {0}")]
    Block(#[from] evidence_block::BlockDeviceError),
    #[error("a direct NTFS volume requires recovery media for its generated boot disk")]
    DirectVolumeRecoveryRequired,
    #[error("database error: {0}")]
    Database(#[from] DbError),
    #[error("source metadata could not be read: {0}")]
    SourceMetadata(#[from] std::io::Error),
    #[error("source is not ready: {0}")]
    SourceNotReady(String),
    #[error("emulation target was not found: {0}")]
    NotFound(String),
    #[error("source cannot be emulated: {0}")]
    Unsupported(String),
    #[error("filesystem reader could not be opened: {0}")]
    Reader(String),
    #[error("emulation catalog error: {0}")]
    Catalog(String),
}

impl From<SourceMediaError> for EmulationPlanError {
    fn from(error: SourceMediaError) -> Self {
        match error {
            SourceMediaError::Database(error) => Self::Database(error),
            SourceMediaError::Io(error) => Self::SourceMetadata(error),
            SourceMediaError::Reader(message) => Self::Reader(message),
        }
    }
}

impl domain::error::ServiceErrorCategory for EmulationPlanError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Preflight(error) => error.category(),
            Self::OsRelease(artifacts_linux::LinuxArtifactError::Io(_)) => {
                domain::error::ErrorCategory::Io
            }
            Self::OsRelease(artifacts_linux::LinuxArtifactError::Unsupported { .. }) => {
                domain::error::ErrorCategory::Unsupported
            }
            Self::OsRelease(_) => domain::error::ErrorCategory::Parser,
            Self::DerivedVolume(evidence_emulation::EmulationError::InvalidDerivedVolume(_)) => {
                domain::error::ErrorCategory::Unsupported
            }
            Self::DerivedVolume(evidence_emulation::EmulationError::InvalidMediaMapping(_)) => {
                domain::error::ErrorCategory::Unsupported
            }
            Self::DerivedVolume(_) | Self::Block(_) => domain::error::ErrorCategory::Io,
            Self::Database(_) | Self::SourceMetadata(_) | Self::Reader(_) | Self::Catalog(_) => {
                domain::error::ErrorCategory::Io
            }
            Self::SourceNotReady(_) | Self::NotFound(_) => domain::error::ErrorCategory::Validation,
            Self::Unsupported(_) | Self::DirectVolumeRecoveryRequired => {
                domain::error::ErrorCategory::Unsupported
            }
        }
    }
}
