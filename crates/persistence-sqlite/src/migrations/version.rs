use std::collections::HashSet;

use rusqlite::Connection;

use crate::connection::{DbError, DbResult};

/// Both storage owners inspect the history on their current connection or transaction.
pub trait MigrationHistory {
    fn migration_version(&self, registry: &[(&str, &str)]) -> DbResult<Option<String>>;
    fn pending_migrations<'a>(
        &self,
        registry: &'a [(&'a str, &'a str)],
    ) -> DbResult<&'a [(&'a str, &'a str)]>;
}

impl MigrationHistory for Connection {
    /// Registry order defines the version. Unknown versions remain visible to read-only callers.
    fn migration_version(&self, registry: &[(&str, &str)]) -> DbResult<Option<String>> {
        let applied = recorded_names(self)?;
        let known = registry
            .iter()
            .map(|&(name, _)| name)
            .collect::<HashSet<_>>();
        if let Some(unknown) = applied
            .iter()
            .rev()
            .find(|name| !known.contains(name.as_str()))
        {
            return Ok(Some(unknown.clone()));
        }
        let count = prefix_len(&applied, registry)?;
        Ok(registry[..count].last().map(|&(name, _)| name.to_owned()))
    }

    fn pending_migrations<'a>(
        &self,
        registry: &'a [(&'a str, &'a str)],
    ) -> DbResult<&'a [(&'a str, &'a str)]> {
        let applied = recorded_names(self)?;
        Ok(&registry[prefix_len(&applied, registry)?..])
    }
}

fn recorded_names(conn: &Connection) -> DbResult<Vec<String>> {
    let has_table: bool = conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM main.sqlite_schema WHERE type='table' AND name='schema_migrations' COLLATE NOCASE)",
        [],
        |row| row.get(0),
    )?;
    if !has_table {
        return Ok(Vec::new());
    }
    let mut statement = conn.prepare("SELECT name FROM main.schema_migrations ORDER BY id")?;
    let rows = statement.query_map([], |row| row.get::<_, String>(0))?;
    Ok(rows.collect::<rusqlite::Result<_>>()?)
}

fn prefix_len(applied: &[String], registry: &[(&str, &str)]) -> DbResult<usize> {
    let names = applied.iter().map(String::as_str).collect::<HashSet<_>>();
    let count = registry
        .iter()
        .take_while(|(name, _)| names.contains(name))
        .count();
    if count != applied.len() {
        return Err(DbError::Migration(
            "Migration history is incomplete or incompatible with the schema registry".into(),
        ));
    }
    Ok(count)
}
