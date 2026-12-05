use thiserror::Error;

/// Typed error for parallel filesystem enumeration.
#[derive(Debug, Error)]
pub enum ParallelEnumError {
    #[error("Cancelled")]
    Cancelled,
    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),
    #[error("MFT parameter error: {0}")]
    MftParams(String),
    #[error("NTFS materialization resource limit: {0}")]
    MftResourceLimit(&'static str),
    #[error("Database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("Staging persistence error: {0}")]
    Staging(#[from] persistence_sqlite::DbError),
    #[error("Invalid deferred NTFS partition plan")]
    InvalidPlan,
    #[error("Filesystem enumeration error: {0}")]
    Filesystem(String),
}

impl From<String> for ParallelEnumError {
    fn from(msg: String) -> Self {
        Self::MftParams(msg)
    }
}

impl From<&str> for ParallelEnumError {
    fn from(msg: &str) -> Self {
        Self::MftParams(msg.to_owned())
    }
}

impl ParallelEnumError {
    pub(crate) fn resource_or_control_error(&self) -> Option<transport::CommandError> {
        use transport::{ErrorCategory, ServiceErrorCategory};
        if let Some(error) = source_kernel::resource_budget::ResourceError::find(self) {
            return Some(transport::CommandError::from_typed_service_error(*error));
        }
        match self.category() {
            ErrorCategory::Timeout => Some(transport::CommandError::timeout(self.to_string())),
            ErrorCategory::Cancelled => Some(transport::CommandError::cancelled(self.to_string())),
            _ => None,
        }
    }

    pub(super) fn check_active(
        cancel: &std::sync::atomic::AtomicBool,
        deadline_unix_ms: Option<u64>,
    ) -> Result<(), Self> {
        evidence_core::reader::check_read_control(cancel, deadline_unix_ms).map_err(|error| {
            match error.kind() {
                std::io::ErrorKind::Interrupted => Self::Cancelled,
                _ => Self::Io(error),
            }
        })
    }
}

impl transport::ServiceErrorCategory for ParallelEnumError {
    fn category(&self) -> transport::ErrorCategory {
        match self {
            Self::Cancelled => transport::ErrorCategory::Cancelled,
            Self::Io(error) if error.kind() == std::io::ErrorKind::TimedOut => {
                transport::ErrorCategory::Timeout
            }
            Self::Io(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                transport::ErrorCategory::Cancelled
            }
            Self::Io(_) | Self::Db(_) => transport::ErrorCategory::Io,
            Self::MftParams(_) | Self::MftResourceLimit(_) | Self::InvalidPlan => {
                transport::ErrorCategory::Validation
            }
            Self::Staging(error) => match error.category() {
                persistence_sqlite::DbErrorCategory::Cancelled => {
                    transport::ErrorCategory::Cancelled
                }
                persistence_sqlite::DbErrorCategory::Timeout => transport::ErrorCategory::Timeout,
                persistence_sqlite::DbErrorCategory::Io => transport::ErrorCategory::Io,
                persistence_sqlite::DbErrorCategory::Internal => transport::ErrorCategory::Internal,
            },
            Self::Filesystem(_) => transport::ErrorCategory::Parser,
        }
    }
}
