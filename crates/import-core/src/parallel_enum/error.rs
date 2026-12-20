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
    pub(crate) fn resource_or_control_error(
        &self,
    ) -> Option<crate::native_catalog_service::NativeCatalogError> {
        use crate::native_catalog_service::NativeCatalogError as CatalogBuildError;
        use domain::error::{ErrorCategory, ServiceErrorCategory};
        if let Self::MftResourceLimit(reason) = self {
            return Some(CatalogBuildError::ParallelEnumeration(
                Self::MftResourceLimit(reason),
            ));
        }
        if let Some(error) = source_kernel::resources::ResourceError::find(self) {
            return Some(CatalogBuildError::Resource(*error));
        }
        match self.category() {
            ErrorCategory::Timeout => Some(CatalogBuildError::Io(std::io::Error::from(
                std::io::ErrorKind::TimedOut,
            ))),
            ErrorCategory::Cancelled => Some(CatalogBuildError::Cancelled),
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

impl domain::error::ServiceErrorCategory for ParallelEnumError {
    fn category(&self) -> domain::error::ErrorCategory {
        match self {
            Self::Cancelled => domain::error::ErrorCategory::Cancelled,
            Self::Io(error) if error.kind() == std::io::ErrorKind::TimedOut => {
                domain::error::ErrorCategory::Timeout
            }
            Self::Io(error) if error.kind() == std::io::ErrorKind::Interrupted => {
                domain::error::ErrorCategory::Cancelled
            }
            Self::Io(_) => domain::error::ErrorCategory::Io,
            Self::MftParams(_) | Self::MftResourceLimit(_) | Self::InvalidPlan => {
                domain::error::ErrorCategory::Validation
            }
            Self::Staging(error) => match error.category() {
                persistence_sqlite::DbErrorCategory::Cancelled => {
                    domain::error::ErrorCategory::Cancelled
                }
                persistence_sqlite::DbErrorCategory::Timeout => {
                    domain::error::ErrorCategory::Timeout
                }
                persistence_sqlite::DbErrorCategory::Io => domain::error::ErrorCategory::Io,
                persistence_sqlite::DbErrorCategory::Internal => {
                    domain::error::ErrorCategory::Internal
                }
            },
            Self::Filesystem(_) => domain::error::ErrorCategory::Parser,
        }
    }
}
