use super::version::MigrationHistory;
use rusqlite::Connection;

use crate::connection::DbResult;

pub(crate) fn run_all(conn: &Connection) -> DbResult<u32> {
    super::runner::run_migrations(conn, super::runner::MIGRATIONS)
}

pub(crate) fn current_version(conn: &Connection) -> DbResult<Option<String>> {
    conn.migration_version(super::runner::MIGRATIONS)
}

pub fn latest_version() -> &'static str {
    super::runner::MIGRATIONS
        .last()
        .map(|(name, _)| *name)
        .expect("migration registry must not be empty")
}
