use super::*;

fn assert_sqlite_read_only(error: &rusqlite::Error) {
    assert_eq!(
        error.sqlite_error_code(),
        Some(rusqlite::ErrorCode::ReadOnly),
        "expected SQLite read-only failure, got {error}"
    );
}

#[test]
fn open_in_memory_can_query() {
    let conn = open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE test_tbl (id INTEGER PRIMARY KEY, val TEXT)")
        .unwrap();
    conn.execute("INSERT INTO test_tbl (val) VALUES ('hello')", [])
        .unwrap();
    let val: String = conn
        .query_row("SELECT val FROM test_tbl WHERE id = 1", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(val, "hello");
}

#[test]
fn open_in_memory_foreign_keys_enabled() {
    let conn = open_in_memory().unwrap();
    let fk: i32 = conn
        .query_row("PRAGMA foreign_keys", [], |row| row.get(0))
        .unwrap();
    assert_eq!(fk, 1);
}

#[test]
fn open_or_create_creates_file() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("subdir").join("test.db");
    assert!(!path.exists());

    let conn = open_or_create(&path).unwrap();
    conn.execute_batch("CREATE TABLE t (id INTEGER)").unwrap();
    assert!(path.exists());
}

#[test]
fn open_or_create_wal_mode() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("wal_test.db");
    let conn = open_or_create(&path).unwrap();
    let journal: String = conn
        .query_row("PRAGMA journal_mode", [], |row| row.get(0))
        .unwrap();
    assert_eq!(journal, "wal");
}

#[test]
fn read_pool_connections_are_read_only() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("read-pool.db");
    {
        let connection = open_or_create(&path).unwrap();
        connection
            .execute_batch("CREATE TABLE marker(value TEXT); INSERT INTO marker VALUES ('ok');")
            .unwrap();
    }
    let pool = crate::read_pool::ReadOnlyDbPool::open(&path).unwrap();
    let session = pool.get().unwrap();
    let connection = crate::session::read_conn(&session);
    let query_only: i64 = connection
        .query_row("PRAGMA query_only", [], |row| row.get(0))
        .unwrap();
    assert_eq!(query_only, 1);
    let error = connection
        .execute("UPDATE marker SET value = 'changed'", [])
        .unwrap_err();
    assert_sqlite_read_only(&error);
}

#[test]
fn writable_connections_wait_for_concurrent_writers() {
    let tmp = tempfile::TempDir::new().unwrap();
    let connection = open_or_create(&tmp.path().join("busy-timeout.db")).unwrap();
    let timeout_ms: i64 = connection
        .query_row("PRAGMA busy_timeout", [], |row| row.get(0))
        .unwrap();
    assert_eq!(timeout_ms, 30_000);
}

#[test]
fn open_existing_fails_if_missing() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("nonexistent.db");
    let result = open_existing(&path);
    assert!(result.is_err());
}

#[test]
fn open_existing_works_on_existing_file() {
    let tmp = tempfile::TempDir::new().unwrap();
    let path = tmp.path().join("existing.db");

    // Create the file first
    let conn_create = open_or_create(&path).unwrap();
    conn_create
        .execute_batch("CREATE TABLE t (id INTEGER)")
        .unwrap();
    drop(conn_create);

    // Now open_existing should work
    let conn = open_existing(&path).unwrap();
    let count: i64 = conn
        .query_row("SELECT COUNT(*) FROM t", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);
}

#[test]
fn case_root_from_connection_resolves_app_db() {
    let tmp = tempfile::TempDir::new().unwrap();
    let connection = rusqlite::Connection::open(tmp.path().join("app.db")).unwrap();
    assert_eq!(
        case_root_from_connection(&connection).unwrap(),
        Some(tmp.path().to_path_buf())
    );
}

#[test]
fn case_root_from_connection_resolves_source_db() {
    let tmp = tempfile::TempDir::new().unwrap();
    let source_dir = tmp.path().join("sources").join("ds-1");
    std::fs::create_dir_all(&source_dir).unwrap();
    let connection = rusqlite::Connection::open(source_dir.join("source.db")).unwrap();
    assert_eq!(
        case_root_from_connection(&connection).unwrap(),
        Some(tmp.path().to_path_buf())
    );
}

#[test]
fn case_root_from_connection_ignores_unrelated_database_names() {
    let tmp = tempfile::TempDir::new().unwrap();
    let connection = rusqlite::Connection::open(tmp.path().join("other.db")).unwrap();
    assert_eq!(case_root_from_connection(&connection).unwrap(), None);

    let memory = open_in_memory().unwrap();
    assert_eq!(case_root_from_connection(&memory).unwrap(), None);
}

#[test]
fn case_read_only_connection_rejects_writes() {
    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("app.db");
    let writer = open_or_create(&path).unwrap();
    crate::runner::run_all(&writer).unwrap();
    let reader = open_existing_case_read_only(&path).unwrap();
    assert_eq!(
        reader
            .query_row("PRAGMA query_only", [], |row| row.get::<_, i64>(0))
            .unwrap(),
        1
    );
    assert!(reader.execute("DELETE FROM reports", []).is_err());
}

#[test]
fn ensure_sqlite_runtime_configured_is_idempotent() {
    ensure_sqlite_runtime_configured();
    ensure_sqlite_runtime_configured();
    let conn = open_in_memory().unwrap();
    let value: i64 = conn.query_row("SELECT 1", [], |row| row.get(0)).unwrap();
    assert_eq!(value, 1);
}

#[path = "connection_contracts.rs"]
mod connection_contracts;

#[path = "graph_index_migration.rs"]
mod graph_index_migration;
