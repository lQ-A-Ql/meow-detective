//! Real owner-created database failures for error-translation contract tests.

use crate::DbError;

/// Produce an operation error containing private schema detail for redaction tests.
pub fn operation_failure() -> DbError {
    let conn = crate::connection::open_in_memory().expect("open error fixture database");
    conn.execute("INSERT INTO private_evidence_credential VALUES(1)", [])
        .expect_err("fixture table must be absent")
        .into()
}

/// Produce an actual SQLite writer conflict without leaking a raw connection.
pub fn competing_writer_failure() -> DbError {
    let database_name = format!(
        "file:fixture-busy-{}?mode=memory&cache=shared",
        uuid::Uuid::new_v4()
    );
    let flags = rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE
        | rusqlite::OpenFlags::SQLITE_OPEN_CREATE
        | rusqlite::OpenFlags::SQLITE_OPEN_URI;
    let mut holder = rusqlite::Connection::open_with_flags(&database_name, flags)
        .expect("open shared lock fixture");
    holder
        .execute_batch("CREATE TABLE conflict(value INTEGER)")
        .expect("create lock fixture");
    let contender = rusqlite::Connection::open_with_flags(&database_name, flags)
        .expect("open competing lock fixture");
    contender
        .busy_timeout(std::time::Duration::ZERO)
        .expect("disable lock wait");
    let _transaction = holder
        .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
        .expect("hold fixture writer");
    contender
        .execute("INSERT INTO conflict VALUES(1)", [])
        .expect_err("competing writer must be rejected")
        .into()
}
