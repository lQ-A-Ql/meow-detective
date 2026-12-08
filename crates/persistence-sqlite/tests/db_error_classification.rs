use domain::error::{ErrorCategory, ServiceErrorCategory};
use persistence_sqlite::DbError;

#[test]
fn database_control_errors_retain_business_categories() {
    for (error, expected) in [
        (DbError::ReadCancelled, ErrorCategory::Cancelled),
        (DbError::ReadTimedOut, ErrorCategory::Timeout),
        (DbError::SourceRevisionChanged, ErrorCategory::Io),
        (
            DbError::Migration("timeout permission filesystem".into()),
            ErrorCategory::Internal,
        ),
    ] {
        assert_eq!(ServiceErrorCategory::category(&error), expected);
    }
}

#[test]
fn database_revision_change_preserves_identity_error_information() {
    let error = DbError::SourceRevisionChanged;
    assert_eq!(
        ServiceErrorCategory::code(&error),
        Some("SOURCE_REVISION_CHANGED")
    );
    assert_eq!(
        ServiceErrorCategory::user_message(&error),
        Some("数据源版本已经变化")
    );
    assert_eq!(ServiceErrorCategory::recoverable(&error), None);
    assert_eq!(ServiceErrorCategory::safe_details(&error), None);
    assert_eq!(ServiceErrorCategory::suggestion(&error), None);
}
