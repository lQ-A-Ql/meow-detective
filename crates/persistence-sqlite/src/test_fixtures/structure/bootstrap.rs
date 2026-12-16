//! Semantic observations for bootstrap and completion persistence contracts.

use domain::structure::RunKey;

use crate::{CaseReadAccess, DbResult};

/// Count target results across every attempt of a run after an atomic completion rollback.
pub fn target_result_count(
    session: &(impl CaseReadAccess + ?Sized),
    key: &RunKey,
) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT COUNT(*) FROM structure_run_targets WHERE case_id=?1 AND run_id=?2",
        rusqlite::params![key.case_id, key.run_id],
        |row| row.get(0),
    )?)
}
