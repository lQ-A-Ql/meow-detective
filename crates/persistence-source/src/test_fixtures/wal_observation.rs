//! Fixed WAL observation fixture for import profiling regressions.

use crate::{session::write_conn, SourceWriteAccess, SourceWriteSession};
use persistence_sqlite::DbResult;
use std::path::Path;

pub fn wal_observation_session(path: &Path) -> DbResult<SourceWriteSession> {
    let connection = crate::control::database::open_database(path, rusqlite::OpenFlags::default())?;
    Ok(SourceWriteSession::from_connection(connection))
}

pub fn populate_wal_observation(access: &(impl SourceWriteAccess + ?Sized)) -> DbResult<()> {
    write_conn(access).execute_batch(
        "PRAGMA journal_mode=WAL;
         CREATE TABLE sample(id INTEGER PRIMARY KEY);
         INSERT INTO sample VALUES(1)",
    )?;
    Ok(())
}
