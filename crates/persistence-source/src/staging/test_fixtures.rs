//! Semantic staging fixtures for downstream tests. No database handle escapes.

mod files;
pub(crate) mod merge;

pub use files::{file, file_count, files, insert_file, StagingFile};

use super::{session::read_conn, StagingReadAccess, StagingSession};
use persistence_sqlite::DbResult;

pub fn reject_completion(staging: &impl super::StagingWriteAccess) -> DbResult<()> {
    read_conn(staging).execute_batch(
        "CREATE TRIGGER reject_done BEFORE INSERT ON staging_meta
         WHEN NEW.key = 'status' AND NEW.value = 'done'
         BEGIN SELECT RAISE(ABORT, 'synthetic completion failure'); END",
    )?;
    Ok(())
}

pub fn in_memory() -> DbResult<StagingSession> {
    let connection = rusqlite::Connection::open_in_memory()?;
    connection.execute_batch("PRAGMA foreign_keys=ON;")?;
    connection.execute_batch(include_str!("../migrations/scripts/staging_001.sql"))?;
    Ok(StagingSession::from_connection(connection))
}

pub fn attached_database_names(staging: &impl StagingReadAccess) -> DbResult<Vec<String>> {
    let mut statement = read_conn(staging).prepare("PRAGMA database_list")?;
    let names = statement
        .query_map([], |row| row.get(1))?
        .collect::<Result<Vec<_>, _>>()?;
    Ok(names)
}
