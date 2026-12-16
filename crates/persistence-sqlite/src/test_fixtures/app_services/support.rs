use crate::{session::read_conn, CaseReadAccess, DbResult};

/// Inventory that must remain empty when an import is cancelled before admission.
pub fn cancelled_import_inventory(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<(u64, u64, u64)> {
    Ok(read_conn(session).query_row(
        "SELECT (SELECT COUNT(*) FROM data_sources), (SELECT COUNT(*) FROM source_revisions), (SELECT COUNT(*) FROM storage_operations)",
        [], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?)
}

pub fn single_import_run_state(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<String> {
    Ok(read_conn(session).query_row("SELECT state FROM structure_runs", [], |row| row.get(0))?)
}

pub fn remove_derived_structure_attempt(
    session: &(impl crate::CaseWriteAccess + ?Sized),
    source: &str,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "DELETE FROM structure_view_attempts WHERE derived_source_id=?1",
        [source],
    )?;
    Ok(())
}

/// Inject an import-set member failure for evidence-event scope rejection tests.
pub fn fail_import_set_member(
    session: &(impl crate::CaseWriteAccess + ?Sized),
    import_set: &str,
    member_index: u32,
) -> DbResult<()> {
    crate::session::write_conn(session).execute("UPDATE linux_import_set_members SET import_state='failed' WHERE import_set_id=?1 AND member_index=?2",rusqlite::params![import_set,member_index])?;
    Ok(())
}

pub fn reject_storage_publication(
    session: &(impl crate::CaseWriteAccess + ?Sized),
) -> DbResult<()> {
    crate::session::write_conn(session).execute_batch("CREATE TRIGGER reject_publication BEFORE UPDATE OF state ON storage_operations WHEN NEW.state='published' BEGIN SELECT RAISE(ABORT,'publication rejected'); END;")?;
    Ok(())
}

pub fn first_import_set_id(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<String> {
    Ok(read_conn(session).query_row(
        "SELECT id FROM linux_import_sets ORDER BY id LIMIT 1",
        [],
        |row| row.get(0),
    )?)
}

/// Remove only the active artifacts result selector for an independent extraction timing trial.
/// Confirmed receipts and their immutable generations remain available as historical results.
pub fn reset_artifacts_capability_for_analysis_trial(
    session: &(impl crate::CaseWriteAccess + ?Sized),
    case_id: &str,
    source_id: &str,
) -> DbResult<()> {
    crate::session::write_conn(session).execute("DELETE FROM source_capability WHERE case_id=?1 AND data_source_id=?2 AND capability='artifacts'",rusqlite::params![case_id,source_id])?;
    Ok(())
}
