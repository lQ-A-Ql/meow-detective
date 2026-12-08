use serde::Serialize;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ErrorCategory {
    Validation,
    Unsupported,
    Io,
    Parser,
    Security,
    External,
    Timeout,
    Cancelled,
    Internal,
}

impl ErrorCategory {
    pub fn as_str(&self) -> &'static str {
        match self {
            Self::Validation => "validation",
            Self::Unsupported => "unsupported",
            Self::Io => "io",
            Self::Parser => "parser",
            Self::Security => "security",
            Self::External => "external",
            Self::Timeout => "timeout",
            Self::Cancelled => "cancelled",
            Self::Internal => "internal",
        }
    }
}

pub trait ServiceErrorCategory {
    fn category(&self) -> ErrorCategory;

    fn code(&self) -> Option<&'static str> {
        None
    }

    fn user_message(&self) -> Option<&'static str> {
        None
    }

    fn recoverable(&self) -> Option<bool> {
        None
    }

    fn safe_details(&self) -> Option<Value> {
        None
    }

    fn suggestion(&self) -> Option<&'static str> {
        None
    }
}

impl ServiceErrorCategory for std::io::Error {
    fn category(&self) -> ErrorCategory {
        ErrorCategory::Io
    }
}

impl ServiceErrorCategory for serde_json::Error {
    fn category(&self) -> ErrorCategory {
        ErrorCategory::Parser
    }
}
