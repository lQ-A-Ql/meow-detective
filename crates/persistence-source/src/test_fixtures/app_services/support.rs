//! Typed source fixture support for app-services tests.

mod analysis_trial;
pub(crate) mod benchmark;
pub(crate) mod browser;
pub use analysis_trial::reset_analysis_trial;
pub(crate) mod ceph_inventory;
pub(crate) mod cephfs_journal_persistence;
pub(crate) mod cephfs_object_reader;

use crate::{
    session::{read_conn, write_conn},
    SourceReadAccess, SourceWriteAccess,
};
use persistence_sqlite::DbResult;

pub fn set_timeline_graph_insert_failure(
    session: &(impl SourceWriteAccess + ?Sized),
    enabled: bool,
) -> DbResult<()> {
    let conn = write_conn(session);
    conn.execute_batch("DROP TRIGGER IF EXISTS reject_timeline_graph;")?;
    if enabled {
        conn.execute_batch("DELETE FROM timeline_projection_meta; CREATE TRIGGER reject_timeline_graph BEFORE INSERT ON graph_nodes WHEN NEW.node_type='timeline_event' BEGIN SELECT RAISE(FAIL,'graph write rejected'); END;")?;
    }
    Ok(())
}

pub fn graph_node_count(session: &(impl SourceReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(read_conn(session).query_row("SELECT COUNT(*) FROM graph_nodes", [], |row| row.get(0))?)
}

pub fn configure_timeline_diagnostic(session: &(impl SourceWriteAccess + ?Sized)) -> DbResult<()> {
    write_conn(session).execute_batch("PRAGMA cache_size=-32768; PRAGMA temp_store=MEMORY;")?;
    Ok(())
}
