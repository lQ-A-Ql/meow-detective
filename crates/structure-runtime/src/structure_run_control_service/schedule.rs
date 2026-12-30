use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::{
    structure::{RunOwner, RunReference, RunState},
    CaseId, JobId,
};
use import_core::pipeline::{global_import_group_gate, ImportInputs};
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::{CaseReadAccess, CaseWriteSession};
use source_kernel::task_runtime::{TaskPriority, TaskRegistrationError, TaskScope};

use crate::structure_runtime::{
    RunTaskCompletion, RunTaskEvent, RunTaskPhase, RuntimeCapabilityPort,
};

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
    pub connection: &'case mut CaseWriteSession,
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

pub fn owned(tasks: &TaskManager, mut request: OwnedRunSchedule<'_>) -> Result<RunScheduleResult> {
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
    if crate::structure_run_service::storage_discovery(&run.submission) {
        let revisions =
            persistence_sqlite::repositories::SourceRevisionRepo::new(&*request.connection);
        let mut sources = std::collections::BTreeSet::new();
        for input in &run.submission.inputs {
            let domain::structure::StructureInputRef::Registered { capture } = input else {
                return Err(StructureRunControlError::InvalidRequest);
            };
            for ancestor in revisions.dependency_revisions(&capture.source)? {
                sources.insert(ancestor.source_id);
            }
        }
        let scope = TaskScope::sources(&case.0, sources, &request.job.0);
        match &mut request.dispatch {
            RunTaskDispatch::Immediate { scope: target }
            | RunTaskDispatch::Queued { scope: target, .. } => *target = scope,
        }
    }
    let scheduled = worker::ScheduledRun {
        database: request
            .connection
            .database_path()
            .filter(|path| !path.as_os_str().is_empty())
            .ok_or(StructureRunControlError::InvalidRequest)?,
        case_root: request.case_root.to_owned(),
        case_id: case,
        owner: request.owner.clone(),
        capabilities: Arc::clone(&request.capabilities),
        cancellation: tasks.cancellation_scope(&request.job.0, &request.owner.attempt_id),
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let inputs = if run.submission.import_options.is_some() {
        Some(
            crate::structure_intake_service::import_inputs(request.connection, &run.submission)
                .map_err(crate::structure_run_service::StructureRunServiceError::from)?,
        )
    } else {
        None
    };
    if let Err(error) = request.capabilities.run_task_event(RunTaskEvent {
        connection: request.connection.read(),
        case_root: request.case_root,
        owner: request.owner,
        job: request.job,
        cancel: &cancel,
        phase: RunTaskPhase::Queued,
    }) {
        registration_failed_for_request(&mut request, &cancel)?;
        return Err(error.into());
    }
    match register(tasks, &request, scheduled, inputs, &cancel) {
        Ok(()) => Ok(RunScheduleResult {
            reference,
            registered: true,
        }),
        Err(TaskRegistrationError::DuplicateTaskId(_)) => Ok(RunScheduleResult {
            reference,
            registered: false,
        }),
        Err(error) => {
            registration_failed_for_request(&mut request, &cancel)?;
            Err(error.into())
        }
    }
}

fn register(
    tasks: &TaskManager,
    request: &OwnedRunSchedule<'_>,
    scheduled: worker::ScheduledRun,
    inputs: Option<ImportInputs>,
    cancel: &Arc<AtomicBool>,
) -> std::result::Result<(), TaskRegistrationError> {
    let worker_cancel = Arc::clone(cancel);
    let id = request.job.0.clone();
    if let Some(inputs) = inputs {
        let scope = match &request.dispatch {
            RunTaskDispatch::Immediate { scope } | RunTaskDispatch::Queued { scope, .. } => scope,
        };
        let registration = tasks.reserve_scoped(id, scope, cancel)?;
        return global_import_group_gate()
            .enqueue(
                &request.owner.key.case_id,
                inputs.clone(),
                cancel.clone(),
                registration,
                move |admission| {
                    worker::execute(scheduled, worker_cancel, Some((inputs, admission)))
                        .map_err(|error| error.to_string())
                },
            )
            .map_err(TaskRegistrationError::Spawn);
    }
    let execute =
        move || worker::execute(scheduled, worker_cancel, None).map_err(|error| error.to_string());
    match &request.dispatch {
        RunTaskDispatch::Immediate { scope } => {
            tasks.spawn_scoped(id, scope.clone(), cancel.clone(), execute)
        }
        RunTaskDispatch::Queued { scope, priority } => {
            tasks.spawn_scoped_parallel(id, scope.clone(), *priority, cancel.clone(), execute)
        }
    }
}

fn registration_failed_for_request(
    request: &mut OwnedRunSchedule<'_>,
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
    request.capabilities.finish_run_task(
        request.connection,
        RunTaskCompletion {
            case_root: request.case_root,
            owner: request.owner,
            job: request.job,
            cancel,
            state: RunState::Interrupted,
        },
    )?;
    Ok(())
}

fn registration_failed_for(
    connection: &mut CaseWriteSession,
    owner: &RunOwner,
    job: &JobId,
) -> Result<()> {
    connection.with_immediate_tx(|transaction| {
        StructureRunRepo::new(transaction).transition_in_transaction(
            owner,
            RunState::Queued,
            RunState::Interrupted,
        )?;
        JobRepo::new(transaction).fail_interrupted(job, "Structure task registration failed")?;
        Ok(())
    })
}
