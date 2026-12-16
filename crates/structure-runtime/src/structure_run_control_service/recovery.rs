use std::path::Path;

use domain::structure::RunState;
use persistence_sqlite::repositories::{
    structure_lifecycle_repo::StructureLifecycleRepo, structure_run_control_repo::RunControlScope,
    structure_run_repo::StructureRunRepo,
};

use persistence_sqlite::CaseWriteSession;

use super::worker::publish;
use super::Result;

pub fn recover_case_runs(
    connection: &mut CaseWriteSession,
    case_root: &Path,
    case_id: &str,
) -> Result<u32> {
    crate::structure_import_service::recover_pending_manifests(connection, case_root, case_id)?;
    let mut recovered = 0;
    let mut after = None;
    loop {
        let ids = StructureLifecycleRepo::new(connection).pending_run_ids(
            case_id,
            after.as_deref(),
            256,
        )?;
        if ids.is_empty() {
            return Ok(recovered);
        }
        for run_id in ids {
            after = Some(run_id.clone());
            let Some(record) =
                StructureRunRepo::new(connection).get(&domain::structure::RunKey {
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
            let state = if matches!(record.state, RunState::Queued | RunState::Running) {
                let cancellation =
                    persistence_sqlite::repositories::structure_run_control_repo::StructureRunControlRepo::new(
                        connection,
                    )
                    .snapshot(&owner)?
                    .cancellation;
                let next = if cancellation == Some(RunControlScope::Run) {
                    RunState::Cancelled
                } else {
                    RunState::Interrupted
                };
                StructureRunRepo::new(connection).transition(&owner, record.state, next)?;
                next
            } else {
                record.state
            };
            publish(connection, case_root, &owner, &job, state)?;
            recovered += 1;
        }
    }
}
