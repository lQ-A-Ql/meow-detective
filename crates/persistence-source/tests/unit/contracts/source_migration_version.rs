use crate::migrations::runner;

#[test]
fn failed_upgrade_keeps_the_previous_schema_and_version_together() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    let before = runner::SOURCE_MIGRATIONS
        .iter()
        .position(|m| m.0 == "source_038_linux_evidence_facts")
        .unwrap();
    runner::run_source_migrations(&conn, &runner::SOURCE_MIGRATIONS[..before]).unwrap();
    let original = runner::current_version(&conn).unwrap();
    conn.execute_batch("DROP TABLE correlation_edges_cache")
        .unwrap();

    let error = runner::run_source_all(&conn).unwrap_err();
    assert!(error
        .to_string()
        .contains("source_039_retire_correlation_edge_cache"));
    assert_eq!(runner::current_version(&conn).unwrap(), original);
    let exists: bool = conn
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_schema WHERE name='linux_evidence_facts')",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert!(!exists);
    assert!(conn.is_autocommit());
}

#[test]
fn initializing_a_source_publishes_one_schema_and_reopening_publishes_nothing() {
    use std::sync::atomic::{AtomicUsize, Ordering};
    use std::sync::Arc;

    let root = tempfile::tempdir().unwrap();
    let path = root.path().join("source.db");
    let mut db = rusqlite::Connection::open(&path).unwrap();
    let observer = rusqlite::Connection::open(&path).unwrap();
    let commits = Arc::new(AtomicUsize::new(0));
    let observed = commits.clone();
    db.commit_hook(Some(move || {
        observed.fetch_add(1, Ordering::Relaxed);
        false
    }))
    .expect("observe SQLite schema commits");
    assert_eq!(
        runner::run_source_all(&db).unwrap() as usize,
        runner::SOURCE_MIGRATIONS.len()
    );
    assert_eq!(commits.load(Ordering::Relaxed), 1);
    assert_eq!(runner::run_source_all(&db).unwrap(), 0);
    assert_eq!(commits.load(Ordering::Relaxed), 1);
    assert_eq!(
        runner::current_version(&observer).unwrap().as_deref(),
        Some(runner::latest_source_version())
    );
}

#[test]
fn source_version_is_monotonic_for_active_migrations() {
    assert!(runner::source_version_is_at_least(
        "source_038_linux_evidence_facts",
        "source_032_deleted_recovery_hashes"
    ));
    assert!(!runner::source_version_is_at_least(
        "source_032_deleted_recovery_hashes",
        "source_038_linux_evidence_facts"
    ));
    assert!(!runner::source_version_is_at_least(
        "source_999_unknown",
        "source_038_linux_evidence_facts"
    ));
}

#[test]
fn fresh_source_schema_contains_control_tables_without_detail_tables() {
    let connection = rusqlite::Connection::open_in_memory().unwrap();
    assert!(runner::run_source_all(&connection).unwrap() > 0);
    for table in [
        "file_entries",
        "artifacts",
        "timeline_events",
        "forensic_fingerprints",
        "android_system_facts",
        "android_packages",
    ] {
        let count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 0, "source SQLite must not create {table}");
    }
    for table in ["source_meta", "data_sources", "graph_nodes", "graph_edges"] {
        let count: i64 = connection
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name = ?1",
                [table],
                |row| row.get(0),
            )
            .unwrap();
        assert_eq!(count, 1, "source control table {table} must exist");
    }
}

#[test]
fn source_with_sqlite_details_is_rejected_without_migration_or_data_changes() {
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch("CREATE TABLE file_entries(id TEXT PRIMARY KEY); INSERT INTO file_entries VALUES ('evidence')").unwrap();
    assert!(runner::run_source_all(&conn).is_err());
    let value: String = conn
        .query_row("SELECT id FROM file_entries", [], |row| row.get(0))
        .unwrap();
    assert_eq!(value, "evidence");
    let migrations: u64 = conn
        .query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE name='schema_migrations'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(migrations, 0);
    assert_eq!(
        runner::latest_source_version(),
        "source_039_retire_correlation_edge_cache"
    );
}
