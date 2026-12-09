use domain::error::{ErrorCategory, ServiceErrorCategory};
use serde::{Deserialize, Serialize};
use serde_json::Value;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ApiErrorDto {
    pub code: String,
    pub message: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Value>,
    pub recoverable: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
}

impl ApiErrorDto {
    pub fn new(code: impl Into<String>, message: impl Into<String>, recoverable: bool) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            category: None,
            details: None,
            recoverable,
            suggestion: None,
        }
    }

    pub fn with_suggestion(mut self, suggestion: impl Into<String>) -> Self {
        self.suggestion = Some(suggestion.into());
        self
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CommandError {
    pub code: String,
    pub message: String,
    pub category: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub details: Option<Box<Value>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub recoverable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub suggestion: Option<String>,
}

impl std::fmt::Display for CommandError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{}:{}] {}", self.category, self.code, self.message)
    }
}

impl CommandError {
    fn new(
        code: impl Into<String>,
        message: impl Into<String>,
        category: ErrorCategory,
        recoverable: bool,
    ) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
            category: category.as_str().to_string(),
            details: None,
            recoverable: Some(recoverable),
            suggestion: None,
        }
    }

    pub fn not_found(entity: &str) -> Self {
        Self::new(
            "NOT_FOUND",
            format!("{} not found", entity),
            ErrorCategory::Validation,
            true,
        )
    }

    pub fn no_active_case() -> Self {
        Self::new(
            "NO_ACTIVE_CASE",
            "No active case. Open or create a case first.",
            ErrorCategory::Validation,
            true,
        )
    }

    pub fn internal(message: impl Into<String>) -> Self {
        Self::new("INTERNAL", message, ErrorCategory::Internal, false)
    }

    pub fn invalid_input(message: impl Into<String>) -> Self {
        Self::new("INVALID_INPUT", message, ErrorCategory::Validation, true)
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self::new("CONFLICT", message, ErrorCategory::Validation, true)
    }

    pub fn evidence_binding_changed(message: impl Into<String>) -> Self {
        Self::new(
            "EVIDENCE_BINDING_CHANGED",
            message,
            ErrorCategory::Validation,
            true,
        )
    }

    pub fn unsupported(message: impl Into<String>) -> Self {
        Self::new("UNSUPPORTED", message, ErrorCategory::Unsupported, true)
    }

    pub fn io(message: impl Into<String>) -> Self {
        Self::new("IO_ERROR", message, ErrorCategory::Io, false)
    }

    pub fn parser(message: impl Into<String>) -> Self {
        Self::new("PARSER_ERROR", message, ErrorCategory::Parser, true)
    }

    pub fn security(message: impl Into<String>) -> Self {
        Self::new("SECURITY_ERROR", message, ErrorCategory::Security, false)
    }

    pub fn external(message: impl Into<String>) -> Self {
        Self::new("EXTERNAL_ERROR", message, ErrorCategory::External, true)
    }

    pub fn timeout(message: impl Into<String>) -> Self {
        Self::new("TIMEOUT", message, ErrorCategory::Timeout, true)
    }

    pub fn cancelled(message: impl Into<String>) -> Self {
        Self::new("CANCELLED", message, ErrorCategory::Cancelled, true)
    }

    pub fn from_typed_service_error<E>(e: E) -> Self
    where
        E: std::fmt::Display + ServiceErrorCategory,
    {
        let msg = e.to_string();
        tracing::error!("Service error: {}", msg);
        let category = e.category();
        let mut command_error = match category {
            ErrorCategory::Timeout => Self::timeout("The operation timed out"),
            ErrorCategory::Cancelled => Self::cancelled("The operation was cancelled"),
            ErrorCategory::Unsupported => {
                Self::unsupported("The requested operation is not supported")
            }
            ErrorCategory::Security => {
                Self::security("The operation was blocked by the current security policy")
            }
            ErrorCategory::Parser => Self::parser("The input could not be parsed reliably"),
            ErrorCategory::External => Self::external("The external dependency returned an error"),
            ErrorCategory::Io => Self::io("A file system operation failed"),
            ErrorCategory::Validation => Self::invalid_input(msg),
            ErrorCategory::Internal => {
                Self::internal("An operation failed. Check logs for details.")
            }
        };
        if let Some(code) = e.code() {
            command_error.code = code.to_string();
        }
        if let Some(message) = e.user_message() {
            command_error.message = message.to_string();
        }
        if let Some(recoverable) = e.recoverable() {
            command_error.recoverable = Some(recoverable);
        }
        command_error.details = e.safe_details().map(Box::new);
        if let Some(suggestion) = e.suggestion() {
            command_error.suggestion = Some(suggestion.to_string());
        }
        command_error
    }

    pub fn from_lock_error(label: &str, e: impl std::fmt::Debug) -> Self {
        tracing::error!("{} lock poisoned: {:?}", label, e);
        Self::internal(format!("{} is temporarily unavailable", label))
    }

    pub fn from_join_error(e: impl std::fmt::Debug) -> Self {
        tracing::error!("Task join error: {:?}", e);
        Self::internal("An internal task failed")
    }
}

impl From<std::io::Error> for CommandError {
    fn from(e: std::io::Error) -> Self {
        tracing::error!("IO error: {:?}", e);
        CommandError::io("A file system operation failed")
    }
}

#[cfg(test)]
#[path = "../tests/unit/errors.rs"]
mod tests;
