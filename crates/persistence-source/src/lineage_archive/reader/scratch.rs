use super::super::{Error, Result};
use persistence_sqlite::DbError;
use rusqlite::Connection;
use std::{
    path::Path,
    sync::atomic::{AtomicBool, Ordering},
};

pub(in crate::lineage_archive) struct ScratchSqlite {
    pub(in crate::lineage_archive) connection: Connection,
    _path: tempfile::TempPath,
}

impl ScratchSqlite {
    pub(in crate::lineage_archive) fn open(
        root: &Path,
        cache_kib: u32,
        schema_sql: &str,
    ) -> Result<Self> {
        persistence_sqlite::ensure_sqlite_runtime_configured();
        let path = tempfile::NamedTempFile::new_in(root)
            .map_err(DbError::Io)?
            .into_temp_path();
        let connection = Connection::open(&path)?;
        let pragmas = format!(
            "PRAGMA page_size=16384;
             PRAGMA locking_mode=EXCLUSIVE;
             PRAGMA journal_mode=MEMORY;
             PRAGMA synchronous=OFF;
             PRAGMA temp_store=MEMORY;
             PRAGMA cache_size=-{cache_kib};
             {schema_sql}"
        );
        connection.execute_batch(&pragmas)?;
        Ok(Self {
            connection,
            _path: path,
        })
    }
}

pub(in crate::lineage_archive) fn check_cancel(cancel: &AtomicBool) -> Result<()> {
    if cancel.load(Ordering::Acquire) {
        Err(Error::Database(DbError::ReadCancelled))
    } else {
        Ok(())
    }
}
