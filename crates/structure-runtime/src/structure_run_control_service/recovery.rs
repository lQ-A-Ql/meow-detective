use std::path::Path;

use domain::structure::RunState;
use persistence_sqlite::repositories::{
    structure_lifecycle_repo::StructureLifecycleRepo, structure_run_repo::StructureRunRepo,
};

use super::worker::{publish, publish_terminal};
use super::Result;

pub fn recover_case_runs(
    connection: &rusqlite::Connection,
    case_root: &Path,
    case_id: &str,
) -> Result<u32> {
    let ids = StructureLifecycleRepo::new(connection).pending_run_ids(case_id, 256)?;
    let runs = StructureRunRepo::new(connection);
    let mut recovered = 0;
    for run_id in ids {
        let Some(record) = runs.get(&domain::structure::RunKey {
            case_id: case_id.to_owned(),
            run_id,
        })?
        else {
            continue;
        };
        let owner = record.registration.owner.clone();
        let Some(job) = record
            .registration
            .job_id
            .as_ref()
            .map(|id| domain::JobId(id.clone()))
        else {
            continue;
        };
        let interrupted = matches!(record.state, RunState::Queued | RunState::Running);
        let state = if interrupted {
            let cancellation =
                persistence_sqlite::repositories::structure_run_control_repo::StructureRunControlRepo::new(
                    connection,
                )
                .snapshot(&owner)?
                .cancellation
                .is_some();
            let next = if cancellation {
                RunState::Cancelled
            } else {
                RunState::Interrupted
            };
            runs.transition(&owner, record.state, next)?;
            next
        } else {
            record.state
        };
        if interrupted || record.state == RunState::Interrupted {
            let submission = serde_json::from_value(record.registration.request.payload.clone())
                .map_err(|_| super::StructureRunControlError::InvalidRequest)?;
            publish_terminal(connection, case_root, &owner, &job, state, &submission)?;
        } else {
            publish(connection, case_root, &owner, &job, state)?;
        }
        recovered += 1;
    }
    Ok(recovered)
}
