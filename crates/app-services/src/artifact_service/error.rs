use analysis_core::analysis_service::AnalysisServiceError;
use evidence_access::file_service::FileServiceError;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ArtifactServiceError {
    #[error(transparent)]
    Binding(#[from] source_kernel::source_runtime::BindingError),
    #[error(transparent)]
    Session(#[from] evidence_access::file_service::EvidenceSessionError),
    #[error("{0}")]
    Bolt(#[from] evidence_access::bolt_reader_service::BoltReadError),
    #[error("database error: {0}")]
    Db(#[from] persistence_sqlite::DbError),
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("extractor error: {0}")]
    Extractor(String),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("unsupported operation: {0}")]
    Unsupported(String),
    #[error("artifact extraction cancelled")]
    Cancelled,
    #[error("other error: {0}")]
    Other(String),
}

impl domain::error::ServiceErrorCategory for ArtifactServiceError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Db(persistence_sqlite::DbError::SourceRevisionChanged) => {
                domain::error::ErrorCategory::Validation
            }
            Self::Binding(error) => error.category(),
            Self::Session(_) => domain::error::ErrorCategory::Validation,
            Self::Bolt(error) => error.category(),
            Self::Db(_) | Self::Io(_) => domain::error::ErrorCategory::Io,
            Self::Extractor(_) => domain::error::ErrorCategory::Parser,
            Self::NotFound(_) | Self::InvalidInput(_) => domain::error::ErrorCategory::Validation,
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
            Self::Binding(error) => error.code(),
            Self::Session(error) => error.code(),
            _ => None,
        }
    }

    fn recoverable(&self) -> Option<bool> {
        match self {
            Self::Binding(error) => error.recoverable(),
            Self::Session(_) => Some(false),
            Self::Bolt(error) => error.recoverable(),
            _ => matches!(self, Self::Cancelled).then_some(true),
        }
    }
}

impl ArtifactServiceError {
    pub fn extractor(message: impl Into<String>) -> Self {
        Self::Extractor(message.into())
    }

    pub fn not_found(message: impl Into<String>) -> Self {
        Self::NotFound(message.into())
    }

    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::InvalidInput(message.into())
    }

    pub fn other(message: impl Into<String>) -> Self {
        Self::Other(message.into())
    }
}

impl From<FileServiceError> for ArtifactServiceError {
    fn from(error: FileServiceError) -> Self {
        match error {
            FileServiceError::Binding(error) => Self::Binding(error),
            FileServiceError::Session(error) => Self::Session(error),
            FileServiceError::Db(error) => Self::Db(error),
            FileServiceError::Run(error) => Self::Other(error.to_string()),
            FileServiceError::Io(error) => Self::Io(error),
            FileServiceError::NotFound(message) => Self::NotFound(message),
            FileServiceError::InvalidInput(message) => Self::InvalidInput(message),
            FileServiceError::DestinationExists => Self::InvalidInput(error.to_string()),
            FileServiceError::Unsupported(message) => Self::Unsupported(message),
            FileServiceError::Integrity(message) => Self::Extractor(message),
            FileServiceError::Cancelled => Self::Cancelled,
            FileServiceError::PathTraversal(message)
            | FileServiceError::Security(message)
            | FileServiceError::Other(message) => Self::Other(message),
        }
    }
}

impl From<AnalysisServiceError> for ArtifactServiceError {
    fn from(error: AnalysisServiceError) -> Self {
        match error {
            AnalysisServiceError::Bolt(error) => Self::Bolt(error),
            AnalysisServiceError::Db(error) => Self::Db(error),
            AnalysisServiceError::Io(error) => Self::Io(error),
            AnalysisServiceError::Scope(error) => Self::Other(error.to_string()),
            AnalysisServiceError::CorruptInput(message) => Self::Extractor(message),
            AnalysisServiceError::Read(message)
            | AnalysisServiceError::Extraction(message)
            | AnalysisServiceError::NotFound(_, message)
            | AnalysisServiceError::Other(message) => Self::Other(message),
            AnalysisServiceError::InvalidInput(message) => Self::InvalidInput(message),
            AnalysisServiceError::Unsupported(message) => Self::Unsupported(message),
            AnalysisServiceError::Cancelled => Self::Cancelled,
            AnalysisServiceError::ResultRetired => {
                Self::InvalidInput("analysis result generation is no longer available".into())
            }
        }
    }
}

impl From<source_kernel::source_db::ReadySourceError> for ArtifactServiceError {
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
