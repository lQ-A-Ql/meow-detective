use std::{
    sync::{atomic::AtomicBool, Arc},
    time::Duration,
};

use domain::structure::RunState;
use domain::structure_query::{CancelRunRequest, RunSummary};
use persistence_sqlite::repositories::structure_run_control_repo::{
    RunControlScope, StructureRunControlRepo,
};
use source_kernel::active_case::ActiveCase;

use crate::structure_run_service::StructureRunExecution;

use super::{metadata, Result, StructureRunControlError, StructureRunControlService};

pub(super) fn cancel(
    service: &StructureRunControlService,
    active: &ActiveCase,
    request: &CancelRunRequest,
    capabilities: Arc<dyn crate::structure_runtime::RuntimeCapabilityPort>,
) -> Result<RunSummary> {
    request
        .validate()
        .map_err(|_| StructureRunControlError::InvalidRequest)?;
    if request.case_id != active.meta.id.0 {
        return Err(StructureRunControlError::Unavailable);
    }
    let scope = metadata::scope(&request.scope)?;
    let waiting = {
        let connection = active
            .connection()
            .map_err(|_| StructureRunControlError::SessionUnavailable)?;
        let run = metadata::run(&connection, &active.meta.id, &request.run_id)?;
        let job = metadata::job(&connection, &run.record)?;
        let owner = &run.record.registration.owner;
        let controls = StructureRunControlRepo::new(&connection);
        if !matches!(run.record.state, RunState::Queued | RunState::Running) {
            controls.validate_request_scope(owner, &scope)?;
            drop(connection);
            return metadata::summary(active, request.run_id.clone());
        }
        controls.cancel(owner, &scope)?;
        if let RunControlScope::Targets { target_ids } = &scope {
            service
                .tasks
                .cancel_consumers(&job.0, &owner.attempt_id, target_ids);
            drop(connection);
            return metadata::summary(active, request.run_id.clone());
        }
        if service.tasks.is_running(&job.0) {
            service.tasks.cancel(&job.0);
            Some(job.0)
        } else if run.record.state == RunState::Queued {
            super::worker::execute_validated_and_publish(
                StructureRunExecution {
                    connection: &connection,
                    case_root: &active.case_root,
                    active_case_id: &active.meta.id,
                    owner,
                    cancel: &Arc::new(AtomicBool::new(true)),
                    capabilities: capabilities.as_ref(),
                },
                &run,
                || {},
            )?;
            None
        } else {
            return Err(StructureRunControlError::WorkerUnavailable);
        }
    };
    if let Some(job) = waiting {
        match service.tasks.wait_task(&job, Duration::from_secs(30)) {
            Some(Ok(())) => {}
            Some(Err(_)) => return Err(StructureRunControlError::BackgroundFailure),
            None if service.tasks.is_running(&job) => {
                return Err(StructureRunControlError::CancellationPending)
            }
            None => {}
        }
    }
    metadata::summary(active, request.run_id.clone())
}
