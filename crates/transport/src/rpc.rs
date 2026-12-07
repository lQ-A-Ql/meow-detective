use crate::{proto::meow::common::v1 as common, CommandError};

pub fn error(error: CommandError) -> common::RpcError {
    let category = match error.category.as_str() {
        "validation" => common::ErrorCategory::Validation,
        "unsupported" => common::ErrorCategory::Unsupported,
        "io" => common::ErrorCategory::Io,
        "parser" => common::ErrorCategory::Parser,
        "security" => common::ErrorCategory::Security,
        "external" => common::ErrorCategory::External,
        "timeout" => common::ErrorCategory::Timeout,
        "cancelled" => common::ErrorCategory::Cancelled,
        _ => common::ErrorCategory::Internal,
    };
    common::RpcError {
        category: category as i32,
        code: error.code,
        message: error.message,
        retryable: error.recoverable == Some(true),
        details: error.details.map(|value| {
            crate::attributes::attribute(*value).expect("safe error details contain valid JSON")
        }),
        suggestion: error.suggestion,
    }
}
