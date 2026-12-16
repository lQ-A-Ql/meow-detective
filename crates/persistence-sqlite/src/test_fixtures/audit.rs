//! Semantic faults for audit publication contract tests.

use crate::{CaseWriteAccess, DbResult};

/// Remove the required ledger to exercise atomic publication failure.
pub fn remove_required_ledger(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    crate::session::write_conn(session).execute_batch("DROP TABLE forensic_ledger")?;
    Ok(())
}
