use super::source_registry::SOURCE_MIGRATIONS;
use persistence_sqlite::{DbError, DbResult};
use rusqlite::Connection;
use std::collections::HashSet;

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
    let has_sqlite_details: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type='table' AND name IN ('file_entries','artifacts','timeline_events'))",
        [], |row| row.get(0))?;
    if has_sqlite_details {
        return Err(DbError::Migration(
            "source format requires Fjall detail ownership; re-import is required".into(),
        ));
    }
    if all_migrations_recorded(conn) {
        return Ok(0);
    }
    conn.execute_batch("CREATE TABLE IF NOT EXISTS schema_migrations (id INTEGER PRIMARY KEY, name TEXT NOT NULL UNIQUE, applied_at TEXT NOT NULL DEFAULT (datetime('now')));")?;
    let mut count = 0;
    for (name, sql) in SOURCE_MIGRATIONS {
        let recorded: bool = conn.query_row(
            "SELECT COUNT(*) > 0 FROM schema_migrations WHERE name = ?1",
            [name],
            |row| row.get(0),
        )?;
        if recorded {
            continue;
        }
        let tx = conn.unchecked_transaction()?;
        tx.execute_batch(sql)
            .map_err(|error| DbError::Migration(format!("Migration {name} failed: {error}")))?;
        tx.execute("INSERT INTO schema_migrations(name) VALUES (?1)", [name])?;
        tx.commit()?;
        count += 1;
    }
    Ok(count)
}

fn all_migrations_recorded(conn: &Connection) -> bool {
    let Ok(mut statement) = conn.prepare("SELECT name FROM schema_migrations") else {
        return false;
    };
    let Ok(rows) = statement.query_map([], |row| row.get::<_, String>(0)) else {
        return false;
    };
    let recorded = rows.filter_map(Result::ok).collect::<HashSet<_>>();
    SOURCE_MIGRATIONS
        .iter()
        .all(|(name, _)| recorded.contains(*name))
}

pub(crate) fn current_version(conn: &Connection) -> DbResult<Option<String>> {
    let has_table: bool = conn.query_row(
        "SELECT COUNT(*) > 0 FROM sqlite_master WHERE type='table' AND name='schema_migrations'",
        [],
        |row| row.get(0),
    )?;
    if !has_table {
        return Ok(None);
    }

    let mut statement = conn.prepare("SELECT name FROM schema_migrations ORDER BY id")?;
    let applied = statement
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    if applied.is_empty() {
        return Ok(None);
    }
    let registry = super::source_registry::SOURCE_MIGRATIONS;
    let known = registry
        .iter()
        .map(|(name, _)| *name)
        .collect::<HashSet<_>>();
    if let Some(unknown) = applied
        .iter()
        .rev()
        .find(|name| !known.contains(name.as_str()))
    {
        return Ok(Some(unknown.clone()));
    }
    let applied = applied.iter().map(String::as_str).collect::<HashSet<_>>();
    Ok(registry
        .iter()
        .rev()
        .find(|(name, _)| applied.contains(name))
        .map(|(name, _)| (*name).to_string()))
}
