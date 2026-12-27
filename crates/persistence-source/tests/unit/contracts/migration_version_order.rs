use crate::migrations::runner;
use rusqlite::Connection;

fn migration_log(names: &[&str]) -> Connection {
    let connection = Connection::open_in_memory().expect("open database");
    connection
        .execute_batch(
            "CREATE TABLE schema_migrations (
                 id INTEGER PRIMARY KEY,
                 name TEXT NOT NULL UNIQUE,
                 applied_at TEXT NOT NULL DEFAULT (datetime('now'))
             )",
        )
        .expect("create migration log");
    for name in names {
        connection
            .execute("INSERT INTO schema_migrations(name) VALUES (?1)", [name])
            .expect("insert migration");
    }
    connection
}

#[test]
fn source_version_uses_registry_order_after_an_older_gap_is_repaired() {
    let mut names = runner::SOURCE_MIGRATIONS
        .iter()
        .map(|m| m.0)
        .collect::<Vec<_>>();
    names.reverse();
    let connection = migration_log(&names);

    assert_eq!(
        runner::current_version(&connection).expect("read source version"),
        Some(runner::latest_source_version().to_string())
    );
}

#[test]
fn unknown_migration_remains_visible_for_fail_closed_version_checks() {
    let connection = migration_log(&["source_038_linux_evidence_facts", "source_999_unknown"]);

    assert_eq!(
        runner::current_version(&connection).expect("read source version"),
        Some("source_999_unknown".to_string())
    );
    assert!(runner::run_source_all(&connection).is_err());
}

#[test]
fn unreadable_source_marker_cannot_trigger_a_second_upgrade() {
    let connection = Connection::open_in_memory().unwrap();
    runner::run_source_all(&connection).unwrap();
    connection
        .execute_batch(
            "UPDATE schema_migrations SET name=CAST(name AS BLOB) WHERE name='source_001'",
        )
        .unwrap();
    let changes = connection.total_changes();
    assert!(runner::current_version(&connection).is_err());
    assert!(runner::run_source_all(&connection).is_err());
    assert_eq!(connection.total_changes(), changes);
}
