use artifacts_windows::registry::browser::BrowserError;
use domain::error::{ErrorCategory, ServiceErrorCategory};
use thiserror::Error;

#[derive(Debug, Error)]
pub enum RegistryBrowserError {
    #[error("registry request is invalid")]
    InvalidRequest,
    #[error("registry hive is deleted")]
    DeletedHive,
    #[error("registry session has expired")]
    ExpiredSession,
    #[error("registry source is unavailable")]
    SourceUnavailable,
    #[error("registry hive is locked")]
    LockedHive,
    #[error("registry browser memory budget is exhausted")]
    Busy,
    #[error("registry response exceeds the maximum encoded size")]
    TooLarge,
    #[error("registry runtime is unavailable")]
    Internal,
    #[error("registry log recovery could not be completed")]
    Recovery(Box<domain::registry_browser::RegistryRecovery>),
    #[error(transparent)]
    Parser(#[from] BrowserError),
}
impl ServiceErrorCategory for RegistryBrowserError {
    fn category(&self) -> ErrorCategory {
        match self {
            Self::InvalidRequest | Self::ExpiredSession => ErrorCategory::Validation,
            Self::DeletedHive => ErrorCategory::Unsupported,
            Self::SourceUnavailable => ErrorCategory::Io,
            Self::LockedHive => ErrorCategory::Security,
            Self::Parser(BrowserError::Unsupported | BrowserError::Limit) => {
                ErrorCategory::Unsupported
            }
            Self::Parser(BrowserError::Cancelled) => ErrorCategory::Cancelled,
            Self::Parser(_) => ErrorCategory::Parser,
            Self::Busy | Self::TooLarge => ErrorCategory::Validation,
            Self::Internal => ErrorCategory::Internal,
            Self::Recovery(_) => ErrorCategory::Parser,
        }
    }
    fn code(&self) -> Option<&'static str> {
        Some(match self {
            Self::InvalidRequest
            | Self::Parser(BrowserError::InvalidPath | BrowserError::Limit) => "invalidRequest",
            Self::ExpiredSession => "expiredSession",
            Self::DeletedHive => "deletedHive",
            Self::SourceUnavailable => "sourceUnavailable",
            Self::LockedHive => "lockedHive",
            Self::Parser(BrowserError::NotFound) => "keyNotFound",
            Self::Parser(BrowserError::Corrupt) => "corruptKey",
            Self::Parser(BrowserError::Unsupported) => "unsupportedHive",
            Self::Parser(BrowserError::Cancelled) => "cancelled",
            Self::Busy => "browserBusy",
            Self::TooLarge => "registryResponseTooLarge",
            Self::Internal => "failed",
            Self::Recovery(_) => "recoveryFailed",
        })
    }
    fn user_message(&self) -> Option<&'static str> {
        if matches!(self, Self::DeletedHive) {
            return Some("The selected registry hive is deleted.");
        }
        Some("Registry browser request could not be completed.")
    }
    fn recoverable(&self) -> Option<bool> {
        Some(!matches!(self, Self::DeletedHive | Self::TooLarge))
    }
    fn safe_details(&self) -> Option<serde_json::Value> {
        match self {
            Self::Recovery(report) => Some(serde_json::json!({"recovery":report})),
            _ => None,
        }
    }
}
