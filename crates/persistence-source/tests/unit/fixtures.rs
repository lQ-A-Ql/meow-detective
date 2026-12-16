use crate::{staging::StagingSession, SourceWriteSession};
use persistence_sqlite::DbResult;

pub(super) fn bare_source() -> DbResult<SourceWriteSession> {
    let connection = rusqlite::Connection::open_in_memory()?;
    connection.execute_batch("PRAGMA foreign_keys=ON;")?;
    Ok(SourceWriteSession::from_connection(connection))
}

pub(super) fn bare_staging() -> StagingSession {
    let connection = rusqlite::Connection::open_in_memory().unwrap();
    connection
        .execute_batch(include_str!("../../src/migrations/scripts/staging_001.sql"))
        .unwrap();
    StagingSession::from_connection(connection)
}

pub(super) fn staging_at_path(path: &std::path::Path) -> DbResult<StagingSession> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let connection = crate::control::database::open_database(path, rusqlite::OpenFlags::default())?;
    connection.execute_batch(include_str!("../../src/migrations/scripts/staging_001.sql"))?;
    Ok(StagingSession::from_connection(connection))
}
