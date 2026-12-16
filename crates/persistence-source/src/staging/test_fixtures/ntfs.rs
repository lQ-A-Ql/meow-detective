//! Semantic fault fixtures for NTFS enumeration and path publication tests.

use crate::staging::{session::read_conn, StagingWriteAccess};
use persistence_sqlite::{DbError, DbResult};
use rusqlite::functions::FunctionFlags;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

pub fn reject_fact_path_updates(staging: &impl StagingWriteAccess) -> DbResult<()> {
    read_conn(staging).execute_batch(
        "CREATE TRIGGER no_fact_path_update
         BEFORE UPDATE OF name,parent_record_num ON ntfs_entries
         BEGIN SELECT RAISE(ABORT,'fact mutation'); END",
    )?;
    Ok(())
}

pub fn cancel_on_path_insert(
    staging: &impl StagingWriteAccess,
    record_number: u64,
    signal: Arc<AtomicBool>,
) -> DbResult<()> {
    let conn = read_conn(staging);
    conn.create_scalar_function("cancel_path", 0, FunctionFlags::SQLITE_UTF8, move |_| {
        signal.store(true, Ordering::Release);
        Ok(0)
    })?;
    conn.execute_batch(&format!(
        "CREATE TRIGGER cancel_insert AFTER INSERT ON ntfs_paths
         WHEN NEW.record_num={record_number} BEGIN SELECT cancel_path(); END"
    ))?;
    Ok(())
}

pub fn fail_commit_after_record(
    staging: &impl StagingWriteAccess,
    record_number: u64,
) -> DbResult<()> {
    read_conn(staging).execute_batch(&format!(
        "CREATE TABLE commit_parent(id INTEGER PRIMARY KEY);
         CREATE TABLE commit_child(
             id INTEGER REFERENCES commit_parent(id) DEFERRABLE INITIALLY DEFERRED
         );
         CREATE TRIGGER fail_commit AFTER INSERT ON ntfs_entries
         WHEN NEW.record_num={record_number} BEGIN INSERT INTO commit_child VALUES(99); END;"
    ))?;
    Ok(())
}

pub fn clear_commit_failure(staging: &impl StagingWriteAccess) -> DbResult<()> {
    read_conn(staging).execute_batch("DROP TRIGGER fail_commit")?;
    Ok(())
}

pub fn limit_additional_pages(
    staging: &impl StagingWriteAccess,
    additional_pages: u64,
) -> DbResult<()> {
    let conn = read_conn(staging);
    let pages: u64 = conn.query_row("PRAGMA page_count", [], |row| row.get(0))?;
    conn.pragma_update(
        None,
        "max_page_count",
        pages.saturating_add(additional_pages),
    )?;
    Ok(())
}

pub fn restore_page_limit(staging: &impl StagingWriteAccess) -> DbResult<()> {
    read_conn(staging).pragma_update(None, "max_page_count", 1_000_000u64)?;
    Ok(())
}

pub fn is_disk_full(error: &DbError) -> bool {
    matches!(
        error,
        DbError::Sqlite(rusqlite::Error::SqliteFailure(error, _))
            if error.code == rusqlite::ErrorCode::DiskFull
    )
}

pub fn reject_fact_inserts(staging: &impl StagingWriteAccess) -> DbResult<()> {
    read_conn(staging).execute_batch(
        "CREATE TRIGGER reject_insert BEFORE INSERT ON ntfs_entries
         BEGIN SELECT RAISE(ABORT, 'synthetic stage failure'); END",
    )?;
    Ok(())
}

pub fn reject_completion(staging: &impl StagingWriteAccess) -> DbResult<()> {
    read_conn(staging).execute_batch(
        "CREATE TRIGGER reject_done BEFORE INSERT ON staging_meta
         WHEN NEW.key = 'status' AND NEW.value = 'done'
         BEGIN SELECT RAISE(ABORT, 'synthetic completion failure'); END",
    )?;
    Ok(())
}
