use persistence_sqlite::DbError;
use transport::CommandError;

#[test]
fn database_control_errors_keep_command_category_and_recovery_policy() {
    for (error, category, code, recoverable) in [
        (DbError::ReadCancelled, "cancelled", "CANCELLED", true),
        (DbError::ReadTimedOut, "timeout", "TIMEOUT", true),
        (
            DbError::Migration("timeout permission filesystem".into()),
            "internal",
            "INTERNAL",
            false,
        ),
        (
            DbError::SourceRevisionChanged,
            "io",
            "SOURCE_REVISION_CHANGED",
            false,
        ),
    ] {
        let result = CommandError::from_typed_service_error(error);
        assert_eq!(result.category, category);
        assert_eq!(result.code, code);
        assert_eq!(result.recoverable, Some(recoverable));
        assert!(result.details.is_none());
    }
}

#[test]
fn sqlite_operation_failure_does_not_expose_query_text() {
    let error = persistence_sqlite::test_fixtures::errors::operation_failure();
    let result = CommandError::from_typed_service_error(error);
    assert_eq!(result.category, "io");
    assert_eq!(result.code, "IO_ERROR");
    assert_eq!(result.recoverable, Some(false));
    assert!(!result.message.contains("private_evidence_credential"));
    assert!(result.details.is_none());
}

#[test]
fn competing_sqlite_writers_preserve_busy_recovery_information() {
    let error = persistence_sqlite::test_fixtures::errors::competing_writer_failure();
    assert!(error.is_busy());
    let result = CommandError::from_typed_service_error(error);
    assert_eq!(result.category, "io");
    assert_eq!(result.code, "DB_BUSY");
    assert_eq!(result.message, "数据库正在被其他任务占用，请稍后重试");
    assert_eq!(result.recoverable, Some(true));
    assert_eq!(
        result.suggestion.as_deref(),
        Some("请等待导入、索引或分析任务完成后重试")
    );
    assert!(result.details.is_none());
}
