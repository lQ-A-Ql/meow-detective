use domain::error::{ErrorCategory, ServiceErrorCategory};

#[derive(Debug, thiserror::Error)]
pub enum CarvingError {
    #[error("invalid carving input: {0}")]
    InvalidInput(&'static str),
    #[error("carving input changed")]
    InputChanged,
    #[error("carving source is not ready")]
    SourceNotReady,
    #[error("carving evidence was not found")]
    NotFound,
    #[error("carving provenance is invalid: {0}")]
    InvalidProvenance(&'static str),
    #[error("carving producer terminated")]
    ProducerTerminated,
    #[error("carving was cancelled")]
    Cancelled,
    #[error("carving export target already exists")]
    TargetExists,
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Encoding(#[from] serde_json::Error),
    #[error(transparent)]
    File(#[from] evidence_access::file_service::FileServiceError),
    #[error(transparent)]
    Access(#[from] evidence_access::structure_access::TargetAccessError),
    #[error(transparent)]
    Resource(#[from] source_kernel::resource_budget::ResourceError),
    #[error(transparent)]
    Analysis(#[from] analysis_core::analysis_service::AnalysisServiceError),
    #[error(transparent)]
    Core(#[from] evidence_core::carving::CarveError),
    #[error(transparent)]
    Digest(#[from] evidence_access::digest_service::DigestServiceError),
    #[error(transparent)]
    Cursor(#[from] infrastructure::paging::CursorCodecError),
    #[error(transparent)]
    Object(#[from] artifact_storage::ArtifactStorageError),
    #[error(transparent)]
    Storage(#[from] source_kernel::artifact_storage_service::ArtifactStorageServiceError),
    #[error(transparent)]
    Source(#[from] source_kernel::source_db::ReadySourceError),
}

impl ServiceErrorCategory for CarvingError {
    fn category(&self) -> ErrorCategory {
        match self {
            Self::InvalidInput(_)
            | Self::SourceNotReady
            | Self::NotFound
            | Self::TargetExists
            | Self::Core(evidence_core::carving::CarveError::InvalidRange)
            | Self::Core(evidence_core::carving::CarveError::Limit) => ErrorCategory::Validation,
            Self::InputChanged | Self::InvalidProvenance(_) => ErrorCategory::Security,
            Self::ProducerTerminated => ErrorCategory::Internal,
            Self::Cancelled | Self::Core(evidence_core::carving::CarveError::Cancelled) => {
                ErrorCategory::Cancelled
            }
            Self::Database(error) => ServiceErrorCategory::category(error),
            Self::Io(error) => error.category(),
            Self::Encoding(error) => error.category(),
            Self::File(error) => error.category(),
            Self::Access(error) => error.category(),
            Self::Resource(error) => error.category(),
            Self::Analysis(error) => error.category(),
            Self::Digest(error) => error.category(),
            Self::Cursor(_) => ErrorCategory::Validation,
            Self::Object(_) | Self::Storage(_) => ErrorCategory::Io,
            Self::Source(source_kernel::source_db::ReadySourceError::Db(error)) => {
                ServiceErrorCategory::category(error)
            }
            Self::Source(source_kernel::source_db::ReadySourceError::UnsupportedPlatform {
                ..
            }) => ErrorCategory::Unsupported,
            Self::Source(_) => ErrorCategory::Validation,
            Self::Core(_) => ErrorCategory::Io,
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self {
            Self::InputChanged => Some("EVIDENCE_BINDING_CHANGED"),
            Self::NotFound => Some("NOT_FOUND"),
            Self::TargetExists => Some("CONFLICT"),
            _ if self.category() == ErrorCategory::Cancelled => Some("CANCELLED"),
            _ => None,
        }
    }
}

impl From<rusqlite::Error> for CarvingError {
    fn from(error: rusqlite::Error) -> Self {
        Self::Database(error.into())
    }
}

impl From<domain::SourceScopedIdError> for CarvingError {
    fn from(error: domain::SourceScopedIdError) -> Self {
        Self::Database(error.into())
    }
}
