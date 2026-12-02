use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::{
    structure::{RunOwner, RunState},
    CaseId, JobId,
};
use persistence_sqlite::repositories::{
    job_repo::JobRepo,
    structure_run_repo::{RunRecord, StructureRunRepo},
};
use source_kernel::{
    active_case::ActiveCase,
    task_runtime::{TaskManager, TaskRegistrationError, TaskScope},
};
use transport::dto::{StructureRunRequestDto, StructureRunSubmissionResultDto};

use crate::structure_runtime::RuntimeCapabilityPort;

use super::{metadata, worker, Result, StructureRunControlError, StructureRunControlService};

pub(super) fn start(
    service: &StructureRunControlService,
    active: &ActiveCase,
    request: &StructureRunRequestDto,
) -> Result<StructureRunSubmissionResultDto> {
    request
        .validate()
        .map_err(|_| StructureRunControlError::InvalidRequest)?;
    let connection = active
        .connection()
        .map_err(|_| StructureRunControlError::SessionUnavailable)?;
    let record = metadata::run(&connection, &active.meta.id, &request.run_id)?;
    let job = metadata::job(&connection, &record)?;
    super::schedule_owned_run(
        &connection,
        &active.case_root,
        &active.meta.id,
        &record.registration.owner,
        &job,
        &service.tasks,
        Arc::clone(&service.capabilities),
    )
}

pub fn schedule_owned_run(
    connection: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    owner: &RunOwner,
    job: &JobId,
    tasks: &TaskManager,
    capabilities: Arc<dyn RuntimeCapabilityPort>,
) -> Result<StructureRunSubmissionResultDto> {
    let record = metadata::run(connection, case_id, &owner.key.run_id)?;
    if record.registration.owner != *owner {
        return Err(StructureRunControlError::Unavailable);
    }
    if metadata::job(connection, &record)? != *job {
        return Err(StructureRunControlError::JobBinding);
    }
    let owner = &record.registration.owner;
    let response = metadata::response(&owner.key.run_id, &owner.attempt_id, record.state);
    if record.state != RunState::Queued || tasks.is_running(&job.0) {
        return Ok(response);
    }
    let scheduled = worker::ScheduledRun {
        database: connection
            .path()
            .filter(|path| !path.is_empty())
            .ok_or(StructureRunControlError::InvalidRequest)?
            .into(),
        case_root: case_root.to_owned(),
        case_id: case_id.clone(),
        owner: owner.clone(),
        job: job.clone(),
        capabilities,
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = Arc::clone(&cancel);
    match tasks.spawn_scoped(
        job.0.clone(),
        TaskScope::case(&case_id.0, &job.0),
        cancel,
        move || {
            worker::execute(scheduled, worker_cancel)
                .map_err(|_| "Structure run execution interrupted".into())
        },
    ) {
        Ok(()) | Err(TaskRegistrationError::DuplicateTaskId(_)) => Ok(response),
        Err(error) => {
            registration_failed(connection, &record, job)?;
            Err(error.into())
        }
    }
}

fn registration_failed(
    connection: &rusqlite::Connection,
    record: &RunRecord,
    job: &domain::JobId,
) -> Result<()> {
    let transaction =
        rusqlite::Transaction::new_unchecked(connection, rusqlite::TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
    StructureRunRepo::new(&transaction).transition_in_transaction(
        &record.registration.owner,
        RunState::Queued,
        RunState::Interrupted,
    )?;
    JobRepo::new(&transaction).fail_interrupted(job, "Structure task registration failed")?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok(())
}
