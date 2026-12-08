use domain::error::{ErrorCategory, ServiceErrorCategory};

#[test]
fn category_names_match_public_error_protocol() {
    for (category, expected) in [
        (ErrorCategory::Validation, "validation"),
        (ErrorCategory::Unsupported, "unsupported"),
        (ErrorCategory::Io, "io"),
        (ErrorCategory::Parser, "parser"),
        (ErrorCategory::Security, "security"),
        (ErrorCategory::External, "external"),
        (ErrorCategory::Timeout, "timeout"),
        (ErrorCategory::Cancelled, "cancelled"),
        (ErrorCategory::Internal, "internal"),
    ] {
        assert_eq!(category.as_str(), expected);
        assert_eq!(
            serde_json::to_value(category).expect("serialize error category"),
            serde_json::Value::String(expected.into())
        );
    }
}

#[test]
fn infrastructure_errors_preserve_category_without_message_matching() {
    let error = std::io::Error::new(std::io::ErrorKind::NotFound, "parser timeout");
    assert_eq!(error.category(), ErrorCategory::Io);
    let error = serde_json::from_str::<serde_json::Value>("unfinished")
        .expect_err("invalid JSON must fail");
    assert_eq!(error.category(), ErrorCategory::Parser);
}
