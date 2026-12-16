//! Named Ceph case publication failure fixtures.

use crate::{CaseReadAccess, CaseWriteAccess, CaseWriteSession, DbResult};
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

pub fn first_ceph_scope_id(session: &impl CaseReadAccess, case: &str) -> DbResult<String> {
    Ok(crate::session::read_conn(session).query_row("SELECT id FROM linux_topology_scopes WHERE case_id=?1 AND scope_kind='ceph' ORDER BY id LIMIT 1", [case], |row| row.get(0))?)
}

pub fn registered_source_count(session: &impl CaseReadAccess) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM data_sources",
        [],
        |row| row.get(0),
    )?)
}

pub fn registered_cephfs_source_count(session: &impl CaseReadAccess) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM data_sources WHERE kind='ceph_fs'",
        [],
        |row| row.get(0),
    )?)
}

pub fn fail_ready_state_update(session: &impl CaseWriteAccess, enabled: bool) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    conn.execute_batch("DROP TRIGGER IF EXISTS fail_cephfs_ready_update;")?;
    if enabled {
        conn.execute_batch("CREATE TRIGGER fail_cephfs_ready_update BEFORE UPDATE OF import_state ON data_sources WHEN NEW.kind='ceph_fs' AND NEW.import_state='ready' BEGIN SELECT RAISE(ABORT, 'injected CephFS ready-state failure'); END;")?;
    }
    Ok(())
}

pub fn fail_prepared_ready_update(session: &impl CaseWriteAccess, enabled: bool) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    conn.execute_batch("DROP TRIGGER IF EXISTS fail_cephfs_ready;")?;
    if enabled {
        conn.execute_batch("CREATE TRIGGER fail_cephfs_ready BEFORE UPDATE OF import_state ON data_sources WHEN NEW.kind='ceph_fs' AND NEW.import_state='ready' BEGIN SELECT RAISE(ABORT, 'injected ready failure'); END;")?;
    }
    Ok(())
}

pub fn delete_view_attempt(session: &impl CaseWriteAccess, source: &str) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "DELETE FROM structure_view_attempts WHERE derived_source_id=?1",
        [source],
    )?;
    Ok(())
}

pub fn delete_first_view_input(session: &impl CaseWriteAccess, source: &str) -> DbResult<()> {
    crate::session::write_conn(session).execute("DELETE FROM structure_view_inputs WHERE derived_source_id=?1 AND parent_source_id=(SELECT parent_source_id FROM structure_view_inputs WHERE derived_source_id=?1 ORDER BY parent_source_id LIMIT 1)", [source])?;
    Ok(())
}

pub fn cancel_catalog_preparation(
    session: &CaseWriteSession,
    cancel: Option<Arc<AtomicBool>>,
) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    conn.execute_batch("DROP TRIGGER IF EXISTS cancel_cephfs_prepare;")?;
    if let Some(cancel) = cancel {
        conn.create_scalar_function(
            "cancel_cephfs_publication",
            0,
            rusqlite::functions::FunctionFlags::SQLITE_UTF8,
            move |_| {
                cancel.store(true, Ordering::Release);
                Ok(0)
            },
        )?;
        conn.execute_batch("CREATE TRIGGER cancel_cephfs_prepare AFTER INSERT ON data_source_catalog_publications BEGIN SELECT cancel_cephfs_publication(); END;")?;
    }
    Ok(())
}
