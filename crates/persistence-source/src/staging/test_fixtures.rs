//! Semantic staging fixtures for downstream tests. No database handle escapes.

mod files;
pub(crate) mod merge;
pub(crate) mod ntfs;
mod records;
mod tree;

pub use files::{file, file_count, files, insert_file, StagingFile};
pub use records::{ntfs_count, ntfs_paths, ntfs_records, NtfsPath, NtfsRecord};
pub use tree::{nonempty_media_target, tree_shape, StagingTreeShape};

use super::{session::read_conn, StagingReadAccess, StagingSession};
use persistence_sqlite::DbResult;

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
