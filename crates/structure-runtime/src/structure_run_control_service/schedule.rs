use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::{
    structure::{RunOwner, RunReference, RunState},
    CaseId, JobId,
};
use persistence_sqlite::repositories::{job_repo::JobRepo, structure_run_repo::StructureRunRepo};
use source_kernel::task_runtime::{TaskPriority, TaskRegistrationError, TaskScope};

use crate::structure_runtime::{RunTaskEvent, RunTaskPhase, RuntimeCapabilityPort};

use source_kernel::task_runtime::TaskManager;

use super::{metadata, worker, Result, StructureRunControlError};

pub enum RunTaskDispatch {
    Immediate {
        scope: TaskScope,
    },
    Queued {
        scope: TaskScope,
        priority: TaskPriority,
    },
}

pub struct OwnedRunSchedule<'case> {
    pub connection: &'case rusqlite::Connection,
    pub case_root: &'case Path,
    pub owner: &'case RunOwner,
    pub job: &'case JobId,
    pub capabilities: Arc<dyn RuntimeCapabilityPort>,
    pub dispatch: RunTaskDispatch,
}

pub struct RunScheduleResult {
    pub reference: RunReference,
    pub registered: bool,
}

pub fn owned(tasks: &TaskManager, request: OwnedRunSchedule<'_>) -> Result<RunScheduleResult> {
    let case = CaseId(request.owner.key.case_id.clone());
    let run = metadata::run(request.connection, &case, &request.owner.key.run_id)?;
    if run.record.registration.owner != *request.owner {
        return Err(StructureRunControlError::Unavailable);
    }
    if metadata::job(request.connection, &run.record)? != *request.job {
        return Err(StructureRunControlError::JobBinding);
    }
    let reference = metadata::response(
        &case.0,
        &request.owner.key.run_id,
        &request.owner.attempt_id,
        run.record.state,
    );
    if run.record.state != RunState::Queued || tasks.is_running(&request.job.0) {
        return Ok(RunScheduleResult {
            reference,
            registered: false,
        });
    }
    let scheduled = worker::ScheduledRun {
        database: request
            .connection
            .path()
            .filter(|path| !path.is_empty())
            .ok_or(StructureRunControlError::InvalidRequest)?
            .into(),
        case_root: request.case_root.to_owned(),
        case_id: case,
        owner: request.owner.clone(),
        capabilities: Arc::clone(&request.capabilities),
        cancellation: tasks.cancellation_scope(&request.job.0, &request.owner.attempt_id),
    };
    let cancel = Arc::new(AtomicBool::new(false));
    if let Err(error) = request.capabilities.run_task_event(RunTaskEvent {
        connection: request.connection,
        case_root: request.case_root,
        owner: request.owner,
        job: request.job,
        cancel: &cancel,
        phase: RunTaskPhase::Queued,
    }) {
        registration_failed_for_request(&request, &cancel)?;
        return Err(error.into());
    }
    let worker_cancel = Arc::clone(&cancel);
    let execute =
        move || worker::execute(scheduled, worker_cancel).map_err(|error| error.to_string());
    let registration = match &request.dispatch {
        RunTaskDispatch::Immediate { scope } => tasks.spawn_scoped(
            request.job.0.clone(),
            scope.clone(),
            Arc::clone(&cancel),
            execute,
        ),
        RunTaskDispatch::Queued { scope, priority } => tasks.spawn_scoped_parallel(
            request.job.0.clone(),
            scope.clone(),
            *priority,
            Arc::clone(&cancel),
            execute,
        ),
    };
    match registration {
        Ok(()) => Ok(RunScheduleResult {
            reference,
            registered: true,
        }),
        Err(TaskRegistrationError::DuplicateTaskId(_)) => Ok(RunScheduleResult {
            reference,
            registered: false,
        }),
        Err(error) => {
            registration_failed_for_request(&request, &cancel)?;
            Err(error.into())
        }
    }
}

fn registration_failed_for_request(
    request: &OwnedRunSchedule<'_>,
    cancel: &Arc<AtomicBool>,
) -> Result<()> {
    registration_failed_for(request.connection, request.owner, request.job)?;
    worker::publish(
        request.connection,
        request.case_root,
        request.owner,
        request.job,
        RunState::Interrupted,
    )?;
    if let Some(progress) = request.capabilities.processing_progress() {
        progress.run_changed(
            &crate::structure_run_event_service::structure_run_snapshot_signal(
                request.connection,
                &CaseId(request.owner.key.case_id.clone()),
                request.owner,
            )?,
        );
    }
    request.capabilities.run_task_event(RunTaskEvent {
        connection: request.connection,
        case_root: request.case_root,
        owner: request.owner,
        job: request.job,
        cancel,
        phase: RunTaskPhase::Finished(RunState::Interrupted),
    })?;
    Ok(())
}

fn registration_failed_for(
    connection: &rusqlite::Connection,
    owner: &RunOwner,
    job: &JobId,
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
