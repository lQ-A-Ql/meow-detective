use super::DirectoryWork;
use persistence_sqlite::DbResult;
use rusqlite::{params, Connection, OptionalExtension};
use std::{
    collections::VecDeque,
    path::{Path, PathBuf},
};

const MEMORY_BYTES: usize = 4 * 1024 * 1024;

struct SqliteQueue {
    connection: Connection,
    _file: tempfile::NamedTempFile,
}

pub(super) struct DirectoryQueue {
    memory: VecDeque<DirectoryWork>,
    bytes: usize,
    spill: Option<SqliteQueue>,
    workspace: PathBuf,
}

impl DirectoryQueue {
    pub(super) fn new(workspace: &Path) -> Self {
        Self {
            memory: VecDeque::new(),
            bytes: 0,
            spill: None,
            workspace: workspace.into(),
        }
    }

    pub(super) fn push(&mut self, work: DirectoryWork) -> DbResult<()> {
        let bytes = std::mem::size_of::<DirectoryWork>() + work.path.len() + work.parent.0.len();
        if self.spill.is_none() && self.bytes.saturating_add(bytes) <= MEMORY_BYTES {
            self.bytes += bytes;
            self.memory.push_back(work);
            return Ok(());
        }
        if self.spill.is_none() {
            let file = tempfile::Builder::new()
                .prefix("catalog-queue-")
                .suffix(".db")
                .tempfile_in(&self.workspace)?;
            let connection = persistence_sqlite::connection::open_database(
                file.path(),
                rusqlite::OpenFlags::default(),
            )?;
            connection.execute_batch(
                "PRAGMA journal_mode=OFF; PRAGMA synchronous=OFF;
                 CREATE TABLE directories (
                     id INTEGER PRIMARY KEY, parent TEXT NOT NULL,
                     path TEXT NOT NULL, depth INTEGER NOT NULL
                 );",
            )?;
            self.spill = Some(SqliteQueue {
                connection,
                _file: file,
            });
        }
        self.spill
            .as_ref()
            .expect("queue database initialized")
            .connection
            .execute(
                "INSERT INTO directories(parent,path,depth) VALUES (?1,?2,?3)",
                params![work.parent.0, work.path, work.depth],
            )?;
        Ok(())
    }

    pub(super) fn pop(&mut self) -> DbResult<Option<DirectoryWork>> {
        if let Some(work) = self.memory.pop_front() {
            self.bytes -=
                std::mem::size_of::<DirectoryWork>() + work.path.len() + work.parent.0.len();
            return Ok(Some(work));
        }
        let Some(spill) = &self.spill else {
            return Ok(None);
        };
        let work = spill
            .connection
            .query_row(
                "SELECT id,parent,path,depth FROM directories ORDER BY id LIMIT 1",
                [],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        DirectoryWork {
                            parent: domain::FileEntryId(row.get(1)?),
                            path: row.get(2)?,
                            depth: row.get(3)?,
                        },
                    ))
                },
            )
            .optional()?;
        let Some((id, work)) = work else {
            return Ok(None);
        };
        spill
            .connection
            .execute("DELETE FROM directories WHERE id=?1", [id])?;
        Ok(Some(work))
    }
}
