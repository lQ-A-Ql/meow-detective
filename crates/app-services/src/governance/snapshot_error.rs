#[derive(Debug, thiserror::Error)]
pub enum CaseGovernanceSnapshotError {
    #[error(transparent)]
    Binding(#[from] source_kernel::source_runtime::BindingError),
    #[error(transparent)]
    Session(#[from] evidence_access::file_service::EvidenceSessionError),
    #[error("{0}")]
    Bolt(#[from] evidence_access::bolt_reader_service::BoltReadError),
    #[error("database error: {0}")]
    Db(#[from] persistence_sqlite::DbError),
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

impl domain::error::ServiceErrorCategory for CaseGovernanceSnapshotError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Binding(error) => error.category(),
            Self::Session(_) => domain::error::ErrorCategory::Validation,
            Self::Bolt(error) => error.category(),
            Self::Db(_) | Self::Io(_) => domain::error::ErrorCategory::Io,
            Self::Parser(_) => domain::error::ErrorCategory::Parser,
            Self::Validation(_) => domain::error::ErrorCategory::Validation,
            Self::Unsupported(_) => domain::error::ErrorCategory::Unsupported,
            Self::Other(_) => domain::error::ErrorCategory::Internal,
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self {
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

impl From<crate::governance::GovernanceError> for CaseGovernanceSnapshotError {
    fn from(error: crate::governance::GovernanceError) -> Self {
        match error {
            crate::governance::GovernanceError::Database(error) => Self::Db(error),
            crate::governance::GovernanceError::Parse(error) => Self::Parser(error.to_string()),
            crate::governance::GovernanceError::Validation(message) => Self::Validation(message),
            crate::governance::GovernanceError::Unsupported(message) => Self::Unsupported(message),
            crate::governance::GovernanceError::Internal(message) => Self::Other(message),
        }
    }
}

impl From<crate::graph_service::GraphServiceError> for CaseGovernanceSnapshotError {
    fn from(error: crate::graph_service::GraphServiceError) -> Self {
        match error {
            crate::graph_service::GraphServiceError::Db(error) => Self::Io(error.to_string()),
            crate::graph_service::GraphServiceError::Storage(error) => match error {
                persistence_source::runtime::StorageRuntimeError::SourceNotReady(message) => {
                    Self::Validation(message)
                }
                error => Self::Io(error.to_string()),
            },
            crate::graph_service::GraphServiceError::Json(error) => Self::Parser(error.to_string()),
            crate::graph_service::GraphServiceError::Provenance(error) => {
                Self::Parser(error.to_string())
            }
            crate::graph_service::GraphServiceError::NotFound(message)
            | crate::graph_service::GraphServiceError::InvalidInput(message) => {
                Self::Validation(message)
            }
            crate::graph_service::GraphServiceError::Unsupported(message) => {
                Self::Unsupported(message)
            }
            crate::graph_service::GraphServiceError::Other(message) => Self::Other(message),
            crate::graph_service::GraphServiceError::Cancelled => {
                Self::Other("Case graph projection cancelled".to_string())
            }
        }
    }
}

impl From<crate::artifact_service::ArtifactServiceError> for CaseGovernanceSnapshotError {
    fn from(error: crate::artifact_service::ArtifactServiceError) -> Self {
        match error {
            crate::artifact_service::ArtifactServiceError::Binding(error) => Self::Binding(error),
            crate::artifact_service::ArtifactServiceError::Session(error) => Self::Session(error),
            crate::artifact_service::ArtifactServiceError::Bolt(error) => Self::Bolt(error),
            crate::artifact_service::ArtifactServiceError::Db(error) => Self::Io(error.to_string()),
            crate::artifact_service::ArtifactServiceError::Io(error) => Self::Io(error.to_string()),
            crate::artifact_service::ArtifactServiceError::Extractor(message) => {
                Self::Parser(message)
            }
            crate::artifact_service::ArtifactServiceError::NotFound(message)
            | crate::artifact_service::ArtifactServiceError::InvalidInput(message) => {
                Self::Validation(message)
            }
            crate::artifact_service::ArtifactServiceError::Unsupported(message) => {
                Self::Unsupported(message)
            }
            crate::artifact_service::ArtifactServiceError::Cancelled => {
                Self::Other("Artifact extraction cancelled".to_string())
            }
            crate::artifact_service::ArtifactServiceError::Other(message) => Self::Other(message),
        }
    }
}
