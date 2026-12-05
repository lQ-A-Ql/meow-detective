use domain::{structure::RunState, JobId};
use persistence_sqlite::repositories::{
    structure_run_control_repo::{RunControlScope, StructureRunControlRepo},
    structure_run_repo::StructureRunRepo,
};
use rusqlite::TransactionBehavior;
use std::path::Path;

use super::{Result, StructureRunControlError};

pub fn cancel_source_runs(
    connection: &rusqlite::Connection,
    case_root: &Path,
    case_id: &str,
    source_id: &str,
) -> Result<u32> {
    let mut cancelled = 0;
    loop {
        let runs = StructureRunRepo::new(connection)
            .list_active_runs_for_source(case_id, source_id, 128)?;
        if runs.is_empty() {
            break;
        }
        for run in runs {
            let owner = run.registration.owner.clone();
            let job = JobId(
                run.registration
                    .job_id
                    .clone()
                    .ok_or(StructureRunControlError::JobBinding)?,
            );
            let transaction =
                rusqlite::Transaction::new_unchecked(connection, TransactionBehavior::Immediate)
                    .map_err(persistence_sqlite::DbError::from)?;
            let current = StructureRunRepo::new(&transaction)
                .get(&owner.key)?
                .ok_or(StructureRunControlError::Unavailable)?;
            if current.registration.owner != owner
                || !matches!(current.state, RunState::Queued | RunState::Running)
            {
                continue;
            }
            StructureRunControlRepo::new(&transaction)
                .cancel_in_transaction(&owner, &RunControlScope::Run)?;
            StructureRunRepo::new(&transaction).transition_in_transaction(
                &owner,
                current.state,
                RunState::Cancelled,
            )?;
            transaction
                .commit()
                .map_err(persistence_sqlite::DbError::from)?;
            super::worker::publish(connection, case_root, &owner, &job, RunState::Cancelled)?;
            cancelled += 1;
        }
    }
    Ok(cancelled)
}
