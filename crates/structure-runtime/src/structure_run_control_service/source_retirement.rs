use domain::{structure::RunState, JobId};
use persistence_sqlite::repositories::RunControlScope;
use persistence_sqlite::repositories::StructureRunControlRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::CaseWriteSession;
use std::path::Path;

use super::{Result, StructureRunControlError};

pub fn cancel_source_runs(
    connection: &mut CaseWriteSession,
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
            let changed = connection.with_immediate_tx(|transaction| -> Result<bool> {
                let current = StructureRunRepo::new(transaction)
                    .get(&owner.key)?
                    .ok_or(StructureRunControlError::Unavailable)?;
                if current.registration.owner != owner
                    || !matches!(current.state, RunState::Queued | RunState::Running)
                {
                    return Ok(false);
                }
                StructureRunControlRepo::new(transaction)
                    .cancel_in_transaction(&owner, &RunControlScope::Run)?;
                StructureRunRepo::new(transaction).transition_in_transaction(
                    &owner,
                    current.state,
                    RunState::Cancelled,
                )?;
                Ok(true)
            })?;
            if !changed {
                continue;
            }
            super::worker::publish(connection, case_root, &owner, &job, RunState::Cancelled)?;
            cancelled += 1;
        }
    }
    Ok(cancelled)
}
