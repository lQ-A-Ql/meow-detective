pub(crate) use super::source_registry::SOURCE_MIGRATIONS;
use persistence_sqlite::{DbError, DbResult};
use rusqlite::Connection;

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
    let has_sqlite_details: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name IN ('file_entries','artifacts','timeline_events'))",
        [], |row| row.get(0))?;
    if has_sqlite_details {
        return Err(DbError::Migration(
            "source format requires Fjall detail ownership; re-import is required".into(),
        ));
    }
    let pending = persistence_sqlite::runner::pending_migrations(conn, registry)?;
    if pending.is_empty() {
        return Ok(0);
    }
    conn.execute_batch("CREATE TABLE IF NOT EXISTS schema_migrations (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE, applied_at TEXT NOT NULL DEFAULT (datetime('now')));")?;
    for (name, sql) in pending {
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)
            .map_err(|error| DbError::Migration(format!("Migration {name} failed: {error}")))?;
        tx.execute("INSERT INTO schema_migrations(name) VALUES (?1)", [name])?;
        tx.commit()?;
    }
    Ok(pending.len() as u32)
}

pub(crate) fn current_version(conn: &Connection) -> DbResult<Option<String>> {
    persistence_sqlite::runner::migration_version(conn, SOURCE_MIGRATIONS)
}
