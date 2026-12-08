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
    let connection = rusqlite::Connection::open_in_memory().expect("open SQLite");
    let error = connection
        .execute("INSERT INTO private_evidence_credential VALUES (1)", [])
        .expect_err("missing table must fail");
    let result = CommandError::from_typed_service_error(DbError::from(error));
    assert_eq!(result.category, "io");
    assert_eq!(result.code, "IO_ERROR");
    assert_eq!(result.recoverable, Some(false));
    assert!(!result.message.contains("private_evidence_credential"));
    assert!(result.details.is_none());
}

#[test]
fn competing_sqlite_writers_preserve_busy_recovery_information() {
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
        | rusqlite::OpenFlags::SQLITE_OPEN_CREATE
        | rusqlite::OpenFlags::SQLITE_OPEN_URI;
    let uri = "file:meow_error_classification?mode=memory&cache=shared";
    let writer = rusqlite::Connection::open_with_flags(uri, flags).expect("open shared SQLite");
    writer
        .execute_batch("CREATE TABLE evidence(value INTEGER); BEGIN IMMEDIATE;")
        .expect("hold write transaction");
    let contender =
        rusqlite::Connection::open_with_flags(uri, flags).expect("open competing SQLite");
    let error = contender
        .execute("INSERT INTO evidence VALUES (1)", [])
        .expect_err("concurrent write must fail");
    assert!(matches!(
        error.sqlite_error_code(),
        Some(rusqlite::ErrorCode::DatabaseBusy | rusqlite::ErrorCode::DatabaseLocked)
    ));
    let result = CommandError::from_typed_service_error(DbError::from(error));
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
