//! Named source fixtures for app-services continuation acceptance tests.

use std::path::Path;

use persistence_sqlite::DbResult;

/// A Chromium URL and its corresponding visit used by report acceptance tests.
pub struct ChromiumHistoryRow {
    pub id: i64,
    pub url: String,
    pub title: String,
    pub visit_count: i64,
    pub last_visit_time: i64,
    pub visit_time: i64,
}

/// Write a Chromium History artifact without exposing its SQLite implementation.
pub fn write_chromium_history(path: &Path, rows: &[ChromiumHistoryRow]) -> DbResult<()> {
    let mut database = rusqlite::Connection::open(path)?;
    database.execute_batch(
        "CREATE TABLE urls(id INTEGER PRIMARY KEY, url TEXT, title TEXT, visit_count INTEGER, last_visit_time INTEGER);
         CREATE TABLE visits(id INTEGER PRIMARY KEY, url INTEGER, visit_time INTEGER);",
    )?;
    let transaction = database.transaction()?;
    for row in rows {
        transaction.execute(
            "INSERT INTO urls VALUES (?1, ?2, ?3, ?4, ?5)",
            rusqlite::params![
                row.id,
                row.url,
                row.title,
                row.visit_count,
                row.last_visit_time,
            ],
        )?;
        transaction.execute(
            "INSERT INTO visits VALUES (?1, ?1, ?2)",
            rusqlite::params![row.id, row.visit_time],
        )?;
    }
    transaction.commit()?;
    Ok(())
}
