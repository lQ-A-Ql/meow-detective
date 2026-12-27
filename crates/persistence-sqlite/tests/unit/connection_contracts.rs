use crate::{connection::open_in_memory, runner};
use tempfile::TempDir;

#[test]
fn create_new_db() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("test.db");
    let conn = crate::connection::open_or_create(&db_path).unwrap();
    assert!(db_path.exists());

    let count = runner::run_all(&conn).unwrap();
    assert_eq!(count as usize, runner::MIGRATION_COUNT);
}

#[test]
fn open_existing_db() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("test.db");
    {
        let conn = crate::connection::open_or_create(&db_path).unwrap();
        runner::run_all(&conn).unwrap();
    }
    {
        let conn = crate::connection::open_or_create(&db_path).unwrap();
        let count = runner::run_all(&conn).unwrap();
        assert_eq!(count, 0, "Re-opening should not re-apply migrations");
    }
}

#[test]
fn run_all_migrations() {
    let conn = open_in_memory().unwrap();
    let count = runner::run_all(&conn).unwrap();
    assert_eq!(count as usize, runner::MIGRATION_COUNT);

    for table in [
        "cases",
        "data_sources",
        "jobs",
        "reports",
        "graph_nodes",
        "graph_edges",
    ] {
        let has_table: bool = conn
            .query_row(
                "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type='table' AND name=?1",
                [table],
                |row| row.get(0),
            )
            .unwrap();
        assert!(has_table, "Table '{table}' should exist after migration");
    }
}

#[test]
fn application_schema_omits_source_detail_tables() {
    let conn = open_in_memory().unwrap();
    runner::run_all(&conn).unwrap();

    for table in ["file_entries", "artifacts", "timeline_events"] {
        let exists: bool = conn
            .query_row(
                "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type='table' AND name=?1",
                [table],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!exists, "application database must not own {table}");
    }
}

#[test]
fn application_schema_omits_retired_tables() {
    let conn = open_in_memory().unwrap();
    runner::run_all(&conn).unwrap();

    for table in [
        "tags",
        "tag_bindings",
        "partitions",
        "chain_of_custody",
        "data_source_clusters",
        "storage_object_memberships",
    ] {
        let exists: bool = conn
            .query_row(
                "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type='table' AND name=?1",
                [table],
                |row| row.get(0),
            )
            .unwrap();
        assert!(!exists, "application database must not own {table}");
    }
}

#[test]
fn idempotent_rerun() {
    let conn = open_in_memory().unwrap();
    runner::run_all(&conn).unwrap();
    let count = runner::run_all(&conn).unwrap();
    assert_eq!(count, 0, "Second run should not apply any migrations");
}

#[test]
fn latest_marker_does_not_hide_missing_earlier_migrations() {
    let conn = open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE schema_migrations (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            applied_at TEXT NOT NULL DEFAULT (datetime('now'))
        );",
    )
    .unwrap();
    conn.execute(
        "INSERT INTO schema_migrations (name) VALUES (?1)",
        [runner::latest_version()],
    )
    .unwrap();

    assert!(runner::current_version(&conn).is_err());
    assert!(runner::run_all(&conn).is_err());
    let cases_exists: bool = conn
        .query_row(
            "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type = 'table' AND name = 'cases'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!cases_exists);
}

#[test]
fn corrupt_graph_marker_cannot_recreate_a_retired_table() {
    let conn = open_in_memory().unwrap();
    assert_eq!(runner::run_case_graph_all(&conn).unwrap(), 2);
    conn.execute_batch(
        "UPDATE schema_migrations SET name=CAST(name AS BLOB) WHERE name='case_graph_001'",
    )
    .unwrap();
    assert!(runner::run_case_graph_all(&conn).is_err());
    let counts: (u32, u32) = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM schema_migrations),
                    (SELECT COUNT(*) FROM sqlite_schema WHERE name='case_graph_sources')",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(counts, (2, 0));
}

#[test]
fn locked_migration_history_returns_the_original_sqlite_error() {
    let root = TempDir::new().unwrap();
    let path = root.path().join("case-graph.db");
    let owner = rusqlite::Connection::open(&path).unwrap();
    runner::run_case_graph_all(&owner).unwrap();
    let reader = rusqlite::Connection::open(&path).unwrap();
    reader.busy_timeout(std::time::Duration::ZERO).unwrap();
    owner.execute_batch("BEGIN EXCLUSIVE").unwrap();
    let error = runner::run_case_graph_all(&reader).unwrap_err();
    assert!(
        matches!(error, crate::DbError::Sqlite(ref e) if e.sqlite_error_code() == Some(rusqlite::ErrorCode::DatabaseBusy))
    );
    owner.execute_batch("ROLLBACK").unwrap();
    assert_eq!(runner::run_case_graph_all(&reader).unwrap(), 0);
}

#[test]
fn version_query() {
    let conn = open_in_memory().unwrap();
    let version = runner::current_version(&conn).unwrap();
    assert!(version.is_none());

    runner::run_all(&conn).unwrap();
    let version = runner::current_version(&conn).unwrap();
    assert_eq!(version, Some(runner::latest_version().to_string()));
}

#[test]
fn failed_migration_is_not_marked_applied() {
    let conn = open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE schema_migrations (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            applied_at TEXT NOT NULL DEFAULT (datetime('now'))
        );
        INSERT INTO schema_migrations (name) VALUES ('0001_cases');
        CREATE TABLE cases (
            id TEXT PRIMARY KEY NOT NULL,
            name TEXT NOT NULL,
            number TEXT,
            examiner TEXT,
            created_at TEXT NOT NULL,
            updated_at TEXT NOT NULL
        );
        CREATE TABLE data_sources (
            id TEXT PRIMARY KEY NOT NULL
        );",
    )
    .unwrap();

    let err = runner::run_all(&conn).unwrap_err();
    assert!(format!("{err}").contains("0002_data_sources"));

    let applied: i64 = conn
        .query_row(
            "SELECT COUNT(*) FROM schema_migrations WHERE name = '0002_data_sources'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(applied, 0);
}
