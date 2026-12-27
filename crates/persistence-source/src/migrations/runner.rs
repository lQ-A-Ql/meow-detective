pub(crate) use super::source_registry::SOURCE_MIGRATIONS;
use persistence_sqlite::{DbError, DbResult};
use rusqlite::{Connection, Transaction, TransactionBehavior};

pub fn latest_source_version() -> &'static str {
    SOURCE_MIGRATIONS
        .last()
        .expect("source migration registry must not be empty")
        .0
}

pub fn source_version_is_at_least(actual: &str, minimum: &str) -> bool {
    super::source_registry::version_is_at_least(actual, minimum)
}

pub(crate) fn run_source_all(conn: &Connection) -> DbResult<u32> {
    run_source_migrations(conn, SOURCE_MIGRATIONS)
}

pub(crate) fn run_source_migrations(conn: &Connection, registry: &[(&str, &str)]) -> DbResult<u32> {
    if pending_source_migrations(conn, registry)?.is_empty() {
        return Ok(0);
    }
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    // Another opener may have completed initialization while we waited for the writer.
    let pending = pending_source_migrations(&tx, registry)?;
    tx.execute_batch(
        "CREATE TABLE IF NOT EXISTS schema_migrations (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL UNIQUE,
            applied_at TEXT NOT NULL DEFAULT (datetime('now'))
        )",
    )?;
    for (name, sql) in pending {
        tx.execute_batch(sql)
            .map_err(|error| DbError::Migration(format!("Migration {name} failed: {error}")))?;
        tx.execute("INSERT INTO schema_migrations(name) VALUES (?1)", [name])?;
    }
    tx.commit()?;
    Ok(pending.len() as u32)
}

fn pending_source_migrations<'a>(
    conn: &Connection,
    registry: &'a [(&'a str, &'a str)],
) -> DbResult<&'a [(&'a str, &'a str)]> {
    let has_sqlite_details: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name IN ('file_entries','artifacts','timeline_events'))",
        [], |row| row.get(0))?;
    if has_sqlite_details {
        return Err(DbError::Migration(
            "source format requires Fjall detail ownership; re-import is required".into(),
        ));
    }
    persistence_sqlite::runner::pending_migrations(conn, registry)
}

pub(crate) fn current_version(conn: &Connection) -> DbResult<Option<String>> {
    persistence_sqlite::runner::migration_version(conn, SOURCE_MIGRATIONS)
}
