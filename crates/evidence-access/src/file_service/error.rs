use persistence_sqlite::DbError;
use std::io;
use thiserror::Error;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Error)]
pub enum EvidenceSessionError {
    #[error("evidence session is closed")]
    Closed,
    #[error("evidence session has expired")]
    Expired,
    #[error("evidence session is invalid")]
    Invalid,
}

impl domain::error::ServiceErrorCategory for EvidenceSessionError {
    fn category(&self) -> domain::error::ErrorCategory {
        domain::error::ErrorCategory::Validation
    }

    fn code(&self) -> Option<&'static str> {
        Some(match self {
            Self::Closed => "EVIDENCE_SESSION_CLOSED",
            Self::Expired => "EVIDENCE_SESSION_EXPIRED",
            Self::Invalid => "EVIDENCE_SESSION_INVALID",
        })
    }

    fn recoverable(&self) -> Option<bool> {
        Some(false)
    }
}

#[derive(Debug, Error)]
pub enum FileServiceError {
    #[error(transparent)]
    Session(#[from] EvidenceSessionError),
    #[error(transparent)]
    Binding(#[from] source_kernel::source_runtime::BindingError),
    #[error("database error: {0}")]
    Db(#[from] DbError),
    #[error(transparent)]
    Run(#[from] persistence_sqlite::repositories::RunRepoError),
    #[error("I/O error: {0}")]
    Io(#[from] io::Error),
    #[error("not found: {0}")]
    NotFound(String),
    #[error("invalid input: {0}")]
    InvalidInput(String),
    #[error("destinationPath already exists; set overwrite=true to replace it")]
    DestinationExists,
    #[error("security error: {0}")]
    Security(String),
    #[error("integrity error: {0}")]
    Integrity(String),
    #[error("path traversal: {0}")]
    PathTraversal(String),
    #[error("unsupported: {0}")]
    Unsupported(String),
    #[error("other error: {0}")]
    Other(String),
    #[error("evidence read cancelled")]
    Cancelled,
}

impl From<domain::SourceScopedIdError> for FileServiceError {
    fn from(error: domain::SourceScopedIdError) -> Self {
        Self::Db(DbError::from(error))
    }
}

impl FileServiceError {
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::NotFound(message.into())
    }

    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::InvalidInput(message.into())
    }

    pub fn security(message: impl Into<String>) -> Self {
        Self::Security(message.into())
    }

    pub fn integrity(message: impl Into<String>) -> Self {
        Self::Integrity(message.into())
    }

    pub fn path_traversal(message: impl Into<String>) -> Self {
        Self::PathTraversal(message.into())
    }

    pub fn other(message: impl Into<String>) -> Self {
        Self::Other(message.into())
    }

    /// Returns true when the error indicates a read started past the recorded
    /// end-of-file.  Callers that are only interested in a bounded prefix (such
    /// as header extraction) can treat this as EOF rather than a fatal error.
    pub fn is_read_offset_beyond_size(&self) -> bool {
        matches!(self, Self::Other(message) if message == "Read offset exceeds file size")
    }
}

impl From<String> for FileServiceError {
    fn from(message: String) -> Self {
        Self::InvalidInput(message)
    }
}

impl From<domain::evidence_io::FileRangeError> for FileServiceError {
    fn from(error: domain::evidence_io::FileRangeError) -> Self {
        Self::InvalidInput(error.to_string())
    }
}

impl From<source_kernel::source_db::ReadySourceError> for FileServiceError {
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

impl From<ceph_reconstruction::ceph_reconstruction::CephFsSourceError> for FileServiceError {
    fn from(error: ceph_reconstruction::ceph_reconstruction::CephFsSourceError) -> Self {
        use ceph_reconstruction::ceph_reconstruction::CephFsSourceError;

        match error {
            CephFsSourceError::Cancelled => Self::Cancelled,
            CephFsSourceError::InvalidInput(message) => Self::InvalidInput(message.to_string()),
            CephFsSourceError::IncompleteNamespace
            | CephFsSourceError::RetainedIncompleteSource => Self::Unsupported(error.to_string()),
            CephFsSourceError::PresenceNotProven(_) => Self::Unsupported(error.to_string()),
            CephFsSourceError::CapabilityInsufficient { .. } => {
                Self::Unsupported(error.to_string())
            }
            CephFsSourceError::StalePublication => Self::Other(error.to_string()),
            CephFsSourceError::ProcessingBusy => Self::Other(error.to_string()),
            CephFsSourceError::NamespaceAssembly(_)
            | CephFsSourceError::InconsistentState(_)
            | CephFsSourceError::Namespace(_) => Self::Other(error.to_string()),
            CephFsSourceError::Database(error) => Self::Db(error),
            CephFsSourceError::Io(error) => Self::Io(error),
        }
    }
}

impl From<persistence_source::repositories::CephFsNamespaceRepoError> for FileServiceError {
    fn from(error: persistence_source::repositories::CephFsNamespaceRepoError) -> Self {
        use persistence_source::repositories::CephFsNamespaceRepoError;

        match error {
            CephFsNamespaceRepoError::Database(error) => Self::Db(error),
            CephFsNamespaceRepoError::Invalid(_)
            | CephFsNamespaceRepoError::DeterminismConflict => Self::Other(error.to_string()),
        }
    }
}

impl domain::error::ServiceErrorCategory for FileServiceError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Session(error) => error.category(),
            Self::Binding(error) => error.category(),
            Self::Io(error)
                if error.get_ref().is_some_and(|cause| {
                    cause.is::<source_kernel::source_runtime::SourceInvalidated>()
                }) =>
            {
                domain::error::ErrorCategory::Validation
            }
            Self::Db(_) | Self::Io(_) => domain::error::ErrorCategory::Io,
            Self::NotFound(_) => domain::error::ErrorCategory::Validation,
            Self::InvalidInput(_) | Self::PathTraversal(_) | Self::DestinationExists => {
                domain::error::ErrorCategory::Validation
            }
            Self::Unsupported(_) => domain::error::ErrorCategory::Unsupported,
            Self::Security(_) => domain::error::ErrorCategory::Security,
            Self::Integrity(_) => domain::error::ErrorCategory::Parser,
            Self::Cancelled => domain::error::ErrorCategory::Cancelled,
            Self::Run(_) | Self::Other(_) => domain::error::ErrorCategory::Internal,
        }
    }

    fn code(&self) -> Option<&'static str> {
        if let Self::Db(error) = self {
            return error.code();
        }
        match self {
            Self::Session(error) => error.code(),
            Self::Binding(error) => error.code(),
            Self::DestinationExists => Some("EXPORT_DESTINATION_EXISTS"),
            Self::Io(error)
                if error.get_ref().is_some_and(|cause| {
                    cause.is::<source_kernel::source_runtime::SourceInvalidated>()
                }) =>
            {
                Some("EVIDENCE_BINDING_CHANGED")
            }
            Self::NotFound(message) if message.contains("Preview scope") => {
                Some("PREVIEW_SCOPE_CHANGED")
            }
            Self::Other(message) if message.contains("Prepared") => {
                Some("PREVIEW_PREPARED_UNAVAILABLE")
            }
            Self::Other(message) if message.contains("Preview") => Some("PREVIEW_READ_FAILED"),
            _ => None,
        }
    }

    fn recoverable(&self) -> Option<bool> {
        if let Self::Session(error) = self {
            return error.recoverable();
        }
        if let Self::Db(error) = self {
            return error.recoverable();
        }
        self.code().map(|code| {
            matches!(
                code,
                "PREVIEW_SCOPE_CHANGED"
                    | "PREVIEW_PREPARED_UNAVAILABLE"
                    | "PREVIEW_READ_FAILED"
                    | "EVIDENCE_BINDING_CHANGED"
                    | "EXPORT_DESTINATION_EXISTS"
            )
        })
    }

    fn user_message(&self) -> Option<&'static str> {
        if matches!(self, Self::DestinationExists) {
            return Some("destinationPath already exists; set overwrite=true to replace it");
        }
        if let Self::Db(error) = self {
            return error.user_message();
        }
        None
    }

    fn suggestion(&self) -> Option<&'static str> {
        if let Self::Db(error) = self {
            return error.suggestion();
        }
        None
    }
}
