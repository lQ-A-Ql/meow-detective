use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::{structure::RunReference, structure_query::RunRequest};
use domain::{
    structure::{RunOwner, RunState},
    CaseId, JobId,
};
use persistence_sqlite::repositories::{job_repo::JobRepo, structure_run_repo::StructureRunRepo};
use source_kernel::{
    active_case::ActiveCase,
    task_runtime::{TaskManager, TaskRegistrationError, TaskScope},
};

use crate::structure_runtime::RuntimeCapabilityPort;

use super::{metadata, worker, Result, StructureRunControlError, StructureRunControlService};

pub(super) fn start(
    service: &StructureRunControlService,
    active: &ActiveCase,
    request: &RunRequest,
) -> Result<RunReference> {
    start_with_capabilities(service, active, request, Arc::clone(&service.capabilities))
}

pub(super) fn start_with_capabilities(
    service: &StructureRunControlService,
    active: &ActiveCase,
    request: &RunRequest,
    capabilities: Arc<dyn RuntimeCapabilityPort>,
) -> Result<RunReference> {
    request
        .validate()
        .map_err(|_| StructureRunControlError::InvalidRequest)?;
    if request.case_id != active.meta.id.0 {
        return Err(StructureRunControlError::Unavailable);
    }
    let connection = active
        .connection()
        .map_err(|_| StructureRunControlError::SessionUnavailable)?;
    let record = metadata::run(&connection, &active.meta.id, &request.run_id)?;
    let job = metadata::job(&connection, &record.record)?;
    schedule_validated_run(
        &connection,
        &active.case_root,
        &active.meta.id,
        &record,
        &job,
        &service.tasks,
        capabilities,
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
) -> Result<RunReference> {
    let record = metadata::run(connection, case_id, &owner.key.run_id)?;
    if record.record.registration.owner != *owner {
        return Err(StructureRunControlError::Unavailable);
    }
    if metadata::job(connection, &record.record)? != *job {
        return Err(StructureRunControlError::JobBinding);
    }
    schedule_validated_run(
        connection,
        case_root,
        case_id,
        &record,
        job,
        tasks,
        capabilities,
    )
}

fn schedule_validated_run(
    connection: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    run: &crate::structure_run_service::ValidatedRun,
    job: &JobId,
    tasks: &TaskManager,
    capabilities: Arc<dyn RuntimeCapabilityPort>,
) -> Result<RunReference> {
    let owner = &run.record.registration.owner;
    let response = metadata::response(
        &owner.key.case_id,
        &owner.key.run_id,
        &owner.attempt_id,
        run.record.state,
    );
    if run.record.state != RunState::Queued || tasks.is_running(&job.0) {
        return Ok(response);
    }
    let progress = capabilities.processing_progress();
    let scheduled = worker::ScheduledRun {
        database: connection
            .path()
            .filter(|path| !path.is_empty())
            .ok_or(StructureRunControlError::InvalidRequest)?
            .into(),
        case_root: case_root.to_owned(),
        case_id: case_id.clone(),
        owner: owner.clone(),
        capabilities,
        cancellation: tasks.cancellation_scope(&job.0, &owner.attempt_id),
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
            registration_failed(connection, owner, job)?;
            if let Some(progress) = progress {
                let signal = crate::structure_run_event_service::structure_run_snapshot_signal(
                    connection, case_id, owner,
                )?;
                progress.run_changed(&signal);
            }
            Err(error.into())
        }
    }
}

pub fn registration_failed(
    connection: &rusqlite::Connection,
    owner: &RunOwner,
    job: &domain::JobId,
) -> Result<()> {
    let transaction =
        rusqlite::Transaction::new_unchecked(connection, rusqlite::TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
    StructureRunRepo::new(&transaction).transition_in_transaction(
        owner,
        RunState::Queued,
        RunState::Interrupted,
    )?;
    JobRepo::new(&transaction).fail_interrupted(job, "Structure task registration failed")?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok(())
}
