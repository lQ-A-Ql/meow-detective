use std::{
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};

use domain::structure::RunState;
use domain::structure_query::{CancelRunRequest, RunSummary};
use persistence_sqlite::repositories::{
    JobRepo, RunControlScope, RunRecord, StructureRunControlRepo,
};
use persistence_sqlite::CaseWriteSession;
use source_kernel::source_db::ActiveCase;

use crate::structure_run_service::StructureRunExecution;
use crate::structure_runtime::{RunTaskCompletion, RuntimeCapabilityPort};

use super::{metadata, Result, StructureRunControlError, StructureRunControlService};

pub fn cancel_owned_run(
    tasks: &source_kernel::task_runtime::TaskManager,
    connection: &mut CaseWriteSession,
    root: &std::path::Path,
    owner: &domain::structure::RunOwner,
    capabilities: &dyn RuntimeCapabilityPort,
) -> Result<bool> {
    let case = domain::CaseId(owner.key.case_id.clone());
    let run = metadata::run(connection, &case, &owner.key.run_id)?;
    if run.record.registration.owner != *owner {
        return Err(StructureRunControlError::Unavailable);
    }
    let job = metadata::job(connection, &run.record)?;
    // Settlement also returns true when a queued cancellation has already been
    // finalized. Only report a new request when state still needs to change.
    if run.record.state == RunState::Cancelled
        && JobRepo::new(connection)
            .find_by_id(&job)?
            .is_some_and(|record| record.status == "cancelled")
    {
        return Ok(false);
    }
    let cancel_signal = Arc::new(AtomicBool::new(true));
    let completion = || RunTaskCompletion {
        case_root: root,
        owner,
        job: &job,
        cancel: &cancel_signal,
        state: RunState::Cancelled,
    };
    if !tasks.is_running(&job.0)
        && super::queued_cancellation::settle_live(connection, true, capabilities, completion())?
    {
        return Ok(true);
    }
    if !matches!(run.record.state, RunState::Queued | RunState::Running) {
        return Ok(false);
    }
    let changed = StructureRunControlRepo::new(connection).cancel(owner, &RunControlScope::Run)?;
    tasks.cancel(&job.0);
    if tasks.is_running(&job.0) {
        match tasks.wait_task(&job.0, Duration::from_secs(30)) {
            Some(Ok(())) => {}
            Some(Err(_)) => return Err(StructureRunControlError::BackgroundFailure),
            None if tasks.is_running(&job.0) => {
                return Err(StructureRunControlError::CancellationPending)
            }
            None => {}
        }
    }
    {
        let current = metadata::run(connection, &case, &owner.key.run_id)?;
        if current.record.registration.owner != *owner {
            return Err(StructureRunControlError::Unavailable);
        }
        if current.record.state == RunState::Queued {
            if super::queued_cancellation::settle_live(
                connection,
                false,
                capabilities,
                completion(),
            )? {
                return Ok(changed);
            }
            super::worker::execute_validated_and_publish(
                StructureRunExecution {
                    connection,
                    case_root: root,
                    active_case_id: &case,
                    owner,
                    cancel: &cancel_signal,
                    capabilities,
                },
                &current,
                || {},
            )?;
        } else if current.record.state == RunState::Running {
            return Err(StructureRunControlError::WorkerUnavailable);
        }
    }
    Ok(changed)
}

pub(super) fn cancel(
    service: &StructureRunControlService,
    active: &ActiveCase,
    request: &CancelRunRequest,
    resolve: impl FnOnce(&CaseWriteSession, &RunRecord) -> Result<Arc<dyn RuntimeCapabilityPort>>,
) -> Result<RunSummary> {
    request
        .validate()
        .map_err(|_| StructureRunControlError::InvalidRequest)?;
    if request.case_id != active.meta.id.0 {
        return Err(StructureRunControlError::Unavailable);
    }
    let scope = metadata::scope(&request.scope)?;
    {
        let mut connection = active
            .write_session()
            .map_err(|_| StructureRunControlError::SessionUnavailable)?;
        let run = metadata::run(&*connection, &active.meta.id, &request.run_id)?;
        let job = metadata::job(&*connection, &run.record)?;
        let owner = &run.record.registration.owner;
        let capabilities = resolve(&connection, &run.record)?;
        if matches!(scope, RunControlScope::Run)
            && !service.tasks.is_running(&job.0)
            && super::queued_cancellation::settle_live(
                &mut connection,
                true,
                capabilities.as_ref(),
                RunTaskCompletion {
                    case_root: &active.case_root,
                    owner,
                    job: &job,
                    cancel: &Arc::new(AtomicBool::new(true)),
                    state: RunState::Cancelled,
                },
            )?
        {
            drop(connection);
            return metadata::summary(active, request.run_id.clone());
        }
        if !matches!(run.record.state, RunState::Queued | RunState::Running) {
            StructureRunControlRepo::new(&*connection).validate_request_scope(owner, &scope)?;
            drop(connection);
            return metadata::summary(active, request.run_id.clone());
        }
        if let RunControlScope::Targets { target_ids } = &scope {
            StructureRunControlRepo::new(&*connection).cancel(owner, &scope)?;
            service
                .tasks
                .cancel_consumers(&job.0, &owner.attempt_id, target_ids);
            drop(connection);
            return metadata::summary(active, request.run_id.clone());
        }
        cancel_owned_run(
            &service.tasks,
            &mut connection,
            &active.case_root,
            owner,
            capabilities.as_ref(),
        )?;
    }
    metadata::summary(active, request.run_id.clone())
}
