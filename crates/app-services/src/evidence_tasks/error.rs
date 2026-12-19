use domain::error::{ErrorCategory, ServiceErrorCategory};

#[derive(Debug, thiserror::Error)]
pub enum EvidenceTaskError {
    #[error("evidence task input changed")]
    InputChanged,
    #[error("invalid evidence task input: {0}")]
    InvalidInput(String),
    #[error("evidence task queue is full")]
    QueueFull,
    #[error("evidence task was not found")]
    NotFound,
    #[error("stored evidence task is invalid: {0}")]
    InvalidState(&'static str),
    #[error("evidence task was cancelled")]
    Cancelled,
    #[error(transparent)]
    Database(#[from] persistence_sqlite::DbError),
    #[error(transparent)]
    Io(#[from] std::io::Error),
    #[error(transparent)]
    Encoding(#[from] serde_json::Error),
    #[error(transparent)]
    Identity(#[from] domain::structure::CanonicalIdentityError),
    #[error(transparent)]
    Request(#[from] domain::evidence_task::TaskInputError),
    #[error(transparent)]
    File(#[from] evidence_access::file_service::FileServiceError),
    #[error(transparent)]
    Access(#[from] evidence_access::structure_access::TargetAccessError),
    #[error(transparent)]
    Digest(#[from] evidence_access::digest_service::DigestServiceError),
    #[error(transparent)]
    Carving(#[from] crate::carving_service::CarvingError),
    #[error(transparent)]
    ContentIndex(#[from] crate::content_index_service::ContentIndexError),
    #[error(transparent)]
    Run(#[from] persistence_sqlite::repositories::RunRepoError),
    #[error(transparent)]
    Nested(#[from] crate::nested_evidence_service::NestedEvidenceError),
    #[error(transparent)]
    Control(#[from] structure_runtime::runs::StructureRunControlError),
    #[error(transparent)]
    Registry(#[from] analysis_core::registry_browser_service::RegistryBrowserError),
    #[error(transparent)]
    Registration(#[from] source_kernel::task_runtime::TaskRegistrationError),
    #[error(transparent)]
    Binding(#[from] source_kernel::source_runtime::BindingError),
}

impl ServiceErrorCategory for EvidenceTaskError {
    fn category(&self) -> ErrorCategory {
        match self {
            Self::InputChanged
            | Self::InvalidInput(_)
            | Self::QueueFull
            | Self::NotFound
            | Self::Request(_) => ErrorCategory::Validation,
            Self::InvalidState(_) | Self::Identity(_) | Self::Run(_) => ErrorCategory::Internal,
            Self::Cancelled => ErrorCategory::Cancelled,
            Self::Database(error) => ServiceErrorCategory::category(error),
            Self::Io(error) => error.category(),
            Self::Encoding(error) => error.category(),
            Self::File(error) => error.category(),
            Self::Access(error) => error.category(),
            Self::Digest(error) => error.category(),
            Self::Carving(error) => error.category(),
            Self::ContentIndex(error) => error.category(),
            Self::Nested(error) => error.category(),
            Self::Control(error) => error.category(),
            Self::Registry(error) => error.category(),
            Self::Registration(_) => ErrorCategory::Internal,
            Self::Binding(error) => error.category(),
        }
    }

    fn code(&self) -> Option<&'static str> {
        match self {
            Self::InputChanged => Some("EVIDENCE_BINDING_CHANGED"),
            Self::QueueFull => Some("EVIDENCE_TASK_QUEUE_FULL"),
            Self::NotFound => Some("NOT_FOUND"),
            Self::Cancelled => Some("CANCELLED"),
            Self::InvalidInput(_) | Self::Request(_) => Some("INVALID_INPUT"),
            Self::Digest(error) => error.code(),
            Self::File(error) => error.code(),
            Self::Binding(error) => error.code(),
            Self::Access(error) => error.code(),
            Self::Carving(error) => error.code(),
            Self::ContentIndex(error) => error.code(),
            Self::Registry(error) => error.code(),
            Self::Control(error) => error.code(),
            Self::Nested(error) => error.code(),
            Self::Database(error) => ServiceErrorCategory::code(error),
            _ if self.category() == ErrorCategory::Cancelled => Some("CANCELLED"),
            _ => None,
        }
    }
    fn user_message(&self) -> Option<&'static str> {
        match self {
            Self::Digest(
                error @ evidence_access::digest_service::DigestServiceError::EvidenceChanged,
            ) => error.user_message(),
            _ => None,
        }
    }
    fn recoverable(&self) -> Option<bool> {
        match self {
            Self::Digest(
                error @ evidence_access::digest_service::DigestServiceError::EvidenceChanged,
            ) => error.recoverable(),
            _ => None,
        }
    }
}
