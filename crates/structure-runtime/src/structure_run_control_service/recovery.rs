use std::path::Path;

use domain::structure::{RunKey, RunOwner, RunState};
use persistence_sqlite::repositories::{
    RunControlScope, StructureLifecycleRepo, StructureRunRepo, UnstartedCancellationSettlement,
};
use persistence_sqlite::CaseWriteSession;

use super::{recovery_errors, recovery_failure, Result};

pub fn recover_case_runs(
    connection: &mut CaseWriteSession,
    case_root: &Path,
    case_id: &str,
) -> Result<u32> {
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
            let key = RunKey {
                case_id: case_id.into(),
                run_id,
            };
            recovered += u32::from(recover_one(connection, case_root, &key)?);
        }
    }
}

fn recover_one(connection: &mut CaseWriteSession, root: &Path, key: &RunKey) -> Result<bool> {
    let Some(record) = StructureRunRepo::new(connection).get(key)? else {
        return Ok(false);
    };
    let owner = record.registration.owner.clone();
    let Some(job) = record
        .registration
        .job_id
        .as_ref()
        .map(|id| domain::JobId(id.clone()))
    else {
        return Ok(false);
    };
    if let Some(recovered) = recover_unstarted_cancel(connection, &owner)? {
        return Ok(recovered);
    }
    match crate::structure_import_service::recover_run_manifest(connection, root, key) {
        Ok(_) => {}
        Err(crate::structure_import_service::StructureImportError::Manifest(failure)) => {
            if let Some(recovered) = recover_unstarted_cancel(connection, &owner)? {
                return Ok(recovered);
            }
            recovery_failure::record(connection, &owner, &recovery_errors::manifest(failure))?;
            return Ok(false);
        }
        Err(error) => return Err(error.into()),
    }
    let state = interrupt_unfinished(connection, &owner, record.state)?;
    recovery_failure::publish_or_record(connection, root, &owner, &job, state)
}

fn recover_unstarted_cancel(
    connection: &mut CaseWriteSession,
    owner: &RunOwner,
) -> Result<Option<bool>> {
    use UnstartedCancellationSettlement::{AlreadySettled, NewlySettled, NotHandled};
    Ok(
        match super::queued_cancellation::settle_status(connection, owner, false)? {
            NotHandled => None,
            AlreadySettled => Some(false),
            NewlySettled => Some(true),
        },
    )
}

fn interrupt_unfinished(
    connection: &mut CaseWriteSession,
    owner: &RunOwner,
    state: RunState,
) -> Result<RunState> {
    if !matches!(state, RunState::Queued | RunState::Running) {
        return Ok(state);
    }
    let cancellation = persistence_sqlite::repositories::StructureRunControlRepo::new(connection)
        .snapshot(owner)?
        .cancellation;
    let next = if cancellation == Some(RunControlScope::Run) {
        RunState::Cancelled
    } else {
        RunState::Interrupted
    };
    StructureRunRepo::new(connection).transition(owner, state, next)?;
    Ok(next)
}
