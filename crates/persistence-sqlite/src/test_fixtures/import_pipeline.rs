//! Semantic case fixtures for import publication rollback and race tests.

use crate::{CaseReadAccess, CaseWriteAccess, CaseWriteSession, DbResult};

pub fn delete_source_operations(
    access: &(impl CaseWriteAccess + ?Sized),
    source_id: &str,
) -> DbResult<()> {
    crate::session::write_conn(access).execute(
        "DELETE FROM storage_operations WHERE source_id=?1",
        [source_id],
    )?;
    Ok(())
}

pub fn storage_object_counts(access: &(impl CaseReadAccess + ?Sized)) -> DbResult<(u64, u64)> {
    let connection = crate::session::read_conn(access);
    let objects =
        connection.query_row("SELECT COUNT(*) FROM storage_objects", [], |row| row.get(0))?;
    let versions =
        connection.query_row("SELECT COUNT(*) FROM storage_object_versions", [], |row| {
            row.get(0)
        })?;
    Ok((objects, versions))
}

/// Run a fixture callback when import publication prepares its digest update.
pub fn before_import_digest_write(
    session: &mut CaseWriteSession,
    mut callback: impl FnMut() + Send + 'static,
) -> DbResult<()> {
    session.test_connection_mut().authorizer(Some(
        move |context: rusqlite::hooks::AuthContext<'_>| {
            if matches!(
                context.action,
                rusqlite::hooks::AuthAction::Update {
                    table_name: "storage_operations",
                    column_name: "expected_batch_digest"
                }
            ) {
                callback();
            }
            rusqlite::hooks::Authorization::Allow
        },
    ))?;
    Ok(())
}
