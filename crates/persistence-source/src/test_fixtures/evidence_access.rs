//! Named faults for evidence-access cache and locator regressions.

use crate::SourceWriteAccess;
use domain::DataSourceId;
use persistence_sqlite::DbResult;

/// Remove source-local metadata after the preview descriptor cache is populated.
pub fn delete_source_metadata(session: &(impl SourceWriteAccess + ?Sized)) -> DbResult<()> {
    crate::session::write_conn(session).execute("DELETE FROM data_sources", [])?;
    Ok(())
}

/// Store invalid JSON at the directory locator key used by a native filesystem.
pub fn corrupt_directory_locator(
    session: &(impl SourceWriteAccess + ?Sized),
    source_id: &DataSourceId,
    partition_index: usize,
    filesystem: &str,
    locator_scope: &str,
) -> DbResult<()> {
    let key = format!(
        "filesystem_directory_locators:v2:{}:{}:{}:{}:{}:{}",
        source_id.0.len(),
        source_id.0,
        partition_index,
        filesystem.len(),
        filesystem,
        locator_scope,
    );
    crate::session::write_conn(session).execute(
        "INSERT INTO source_meta (key, value) VALUES (?1, 'not-json')",
        [key],
    )?;
    Ok(())
}

/// Fail a repeated locator write so unchanged discoveries must stay cached.
pub fn reject_locator_rewrites(session: &(impl SourceWriteAccess + ?Sized)) -> DbResult<()> {
    crate::session::write_conn(session).execute_batch(
        "CREATE TRIGGER reject_locator_rewrite
         BEFORE UPDATE ON source_meta
         WHEN OLD.key LIKE 'filesystem_directory_locators:%'
           OR OLD.key LIKE 'filesystem_file_locators:%'
         BEGIN
             SELECT RAISE(ABORT, 'unexpected locator rewrite');
         END;",
    )?;
    Ok(())
}
