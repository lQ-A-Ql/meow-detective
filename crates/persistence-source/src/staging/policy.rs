use persistence_sqlite::DbResult;
use rusqlite::Connection;

#[derive(Debug, serde::Serialize)]
pub struct StagingConnectionPolicy {
    pub page_size: i64,
    pub cache_size: i64,
    pub synchronous: i64,
    pub wal_autocheckpoint: i64,
    pub temp_store: i64,
    pub query_only: i64,
    pub journal_mode: String,
    pub foreign_keys: i64,
    pub locking_mode: String,
}

pub(super) fn read(conn: &Connection) -> DbResult<StagingConnectionPolicy> {
    Ok(StagingConnectionPolicy {
        page_size: conn.query_row("PRAGMA page_size", [], |row| row.get(0))?,
        cache_size: conn.query_row("PRAGMA cache_size", [], |row| row.get(0))?,
        synchronous: conn.query_row("PRAGMA synchronous", [], |row| row.get(0))?,
        wal_autocheckpoint: conn.query_row("PRAGMA wal_autocheckpoint", [], |row| row.get(0))?,
        temp_store: conn.query_row("PRAGMA temp_store", [], |row| row.get(0))?,
        query_only: conn.query_row("PRAGMA query_only", [], |row| row.get(0))?,
        journal_mode: conn.query_row("PRAGMA journal_mode", [], |row| row.get(0))?,
        foreign_keys: conn.query_row("PRAGMA foreign_keys", [], |row| row.get(0))?,
        locking_mode: conn.query_row("PRAGMA locking_mode", [], |row| row.get(0))?,
    })
}

/// Best-effort cleanup uses this checkpoint before removing a workspace directory.
pub fn checkpoint_workspace(path: &std::path::Path) -> DbResult<()> {
    let conn = crate::control::database::open_database(path, rusqlite::OpenFlags::default())?;
    conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);")?;
    Ok(())
}
