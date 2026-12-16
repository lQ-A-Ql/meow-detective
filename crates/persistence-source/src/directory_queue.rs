//! Temporary disk spill for a catalog walk's pending directories.

use domain::FileEntryId;
use persistence_sqlite::DbResult;
use rusqlite::{params, Connection, OptionalExtension};
use std::path::Path;

/// One pending evidence directory, without any storage-specific fields.
#[derive(Debug, PartialEq, Eq)]
pub struct DirectoryQueueEntry {
    pub parent: FileEntryId,
    pub path: String,
    pub depth: u32,
}

/// An owned, temporary FIFO spill whose database is removed when it is dropped.
///
/// This capability exposes only pending-directory operations. Its SQLite
/// connection and temporary path never leave the persistence boundary.
pub struct DirectoryQueueSpill {
    // Keep the connection first so Windows closes it before deleting the file.
    connection: Connection,
    _file: tempfile::NamedTempFile,
}

impl DirectoryQueueSpill {
    pub fn new(workspace: &Path) -> DbResult<Self> {
        let file = tempfile::Builder::new()
            .prefix("catalog-queue-")
            .suffix(".db")
            .tempfile_in(workspace)?;
        let connection =
            crate::control::database::open_database(file.path(), rusqlite::OpenFlags::default())?;
        connection.execute_batch(
            "PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF;
             CREATE TABLE directories (
                 id INTEGER PRIMARY KEY, parent TEXT NOT NULL,
                 path TEXT NOT NULL, depth INTEGER NOT NULL
             );",
        )?;
        Ok(Self {
            connection,
            _file: file,
        })
    }

    pub fn push(&mut self, entry: DirectoryQueueEntry) -> DbResult<()> {
        self.connection.execute(
            "INSERT INTO directories(parent,path,depth) VALUES (?1,?2,?3)",
            params![entry.parent.0, entry.path, entry.depth],
        )?;
        Ok(())
    }

    pub fn pop(&mut self) -> DbResult<Option<DirectoryQueueEntry>> {
        let entry = self
            .connection
            .query_row(
                "SELECT id,parent,path,depth FROM directories ORDER BY id LIMIT 1",
                [],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        DirectoryQueueEntry {
                            parent: FileEntryId(row.get(1)?),
                            path: row.get(2)?,
                            depth: row.get(3)?,
                        },
                    ))
                },
            )
            .optional()?;
        let Some((id, entry)) = entry else {
            return Ok(None);
        };
        self.connection
            .execute("DELETE FROM directories WHERE id=?1", [id])?;
        Ok(Some(entry))
    }
}
