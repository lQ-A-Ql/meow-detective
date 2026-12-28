use crate::artifact_service::ArtifactServiceError;
use domain::error::{ErrorCategory, ServiceErrorCategory};

#[derive(Debug, thiserror::Error)]
pub enum CaseOverviewError {
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Binding(#[from] source_kernel::source_runtime::BindingError),
    #[error(transparent)]
    Session(#[from] evidence_access::file_service::EvidenceSessionError),
    #[error("{0}")]
    Bolt(#[from] evidence_access::bolt_reader_service::BoltReadError),
    #[error("I/O error: {0}")]
    Io(String),
    #[error("parser error: {0}")]
    Parser(String),
    #[error("invalid input: {0}")]
    Validation(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("{0}")]
    Other(String),
}

impl ServiceErrorCategory for CaseOverviewError {
    fn category(&self) -> ErrorCategory {
        match self {
            Self::Database(persistence_sqlite::DbError::SourceRevisionChanged) => {
                ErrorCategory::Validation
            }
            Self::Database(_) => ErrorCategory::Io,
            Self::Binding(error) => error.category(),
            Self::Bolt(error) => error.category(),
            Self::Session(_) | Self::Validation(_) => ErrorCategory::Validation,
            Self::Io(_) => ErrorCategory::Io,
            Self::Parser(_) => ErrorCategory::Parser,
            Self::Unsupported(_) => ErrorCategory::Unsupported,
            Self::Other(_) => ErrorCategory::Internal,
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self {
            Self::Database(persistence_sqlite::DbError::SourceRevisionChanged) => {
                Some("EVIDENCE_BINDING_CHANGED")
            }
            Self::Binding(error) => error.code(),
            Self::Session(error) => error.code(),
            _ => None,
        }
    }

    fn recoverable(&self) -> Option<bool> {
        match self {
            Self::Binding(error) => error.recoverable(),
            Self::Session(_) => Some(false),
            _ => None,
        }
    }
}

impl From<ArtifactServiceError> for CaseOverviewError {
    fn from(error: ArtifactServiceError) -> Self {
        match error {
            ArtifactServiceError::Binding(error) => Self::Binding(error),
            ArtifactServiceError::Session(error) => Self::Session(error),
            ArtifactServiceError::Bolt(error) => Self::Bolt(error),
            ArtifactServiceError::Db(error) => Self::Database(error),
            ArtifactServiceError::Io(error) => Self::Io(error.to_string()),
            ArtifactServiceError::Extractor(message) => Self::Parser(message),
            ArtifactServiceError::NotFound(message)
            | ArtifactServiceError::InvalidInput(message) => Self::Validation(message),
            ArtifactServiceError::Unsupported(message) => Self::Unsupported(message),
            ArtifactServiceError::Cancelled => Self::Other("Artifact extraction cancelled".into()),
            ArtifactServiceError::Other(message) => Self::Other(message),
        }
    }
}
