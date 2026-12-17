use std::sync::Arc;

use domain::{
    structure::{RunReference, RunState},
    structure_query::RetryRunRequest,
};
use persistence_sqlite::repositories::{
    RunControlError, RunControlScope, StructureRunControlRepo, StructureRunRepo,
};
use source_kernel::{source_db::ActiveCase, task_runtime::TaskScope};

use crate::structure_runtime::RuntimeCapabilityPort;

use super::{
    metadata, retry, OwnedRunSchedule, Result, RunTaskDispatch, StructureRunControlError,
    StructureRunControlService,
};

pub(super) fn regenerate(
    service: &StructureRunControlService,
    active: &ActiveCase,
    request: &RetryRunRequest,
    previous_attempt: &str,
    capabilities: Arc<dyn RuntimeCapabilityPort>,
) -> Result<RunReference> {
    let mut connection = active
        .write_session()
        .map_err(|_| StructureRunControlError::SessionUnavailable)?;
    let (owner, job) = connection.with_immediate_tx(|transaction| {
        let run = metadata::run(transaction, &active.meta.id, &request.run_id)?;
        let key = run.record.key();
        let controls = StructureRunControlRepo::new(transaction);
        let request_key = &request.client_request_key;
        if controls
            .publication_retry_request(key, request_key)?
            .is_some()
            || controls.resumed_request(key, request_key)?.is_some()
        {
            return Err(RunControlError::Conflict.into());
        }
        let job = metadata::job(transaction, &run.record)?;
        if let Some(intent) = controls.find_retry(key, request_key)? {
            if intent.previous_state != RunState::Succeeded
                || intent.previous.attempt_id != previous_attempt
            {
                return Err(RunControlError::Conflict.into());
            }
            let attempt = StructureRunRepo::new(transaction)
                .get_attempt(key, &intent.next.attempt_id)?
                .filter(|attempt| attempt.owner == intent.next)
                .ok_or(StructureRunControlError::Unavailable)?;
            return Ok((attempt, job));
        }
        let previous = &run.record.registration.owner;
        if previous.attempt_id != previous_attempt {
            return Err(RunControlError::LostOwner.into());
        }
        if service.tasks.is_running(&job.0) {
            return Err(StructureRunControlError::WorkerActive);
        }
        let next = retry::next_retry_owner(previous, request_key)?;
        let added = controls.retry_in_transaction(
            previous,
            RunState::Succeeded,
            &next,
            &RunControlScope::Run,
            request_key,
        )?;
        retry::complete_attempt_metadata(transaction, active, &next)?;
        Ok::<_, StructureRunControlError>((added.attempt, job))
    })?;
    if owner.state != RunState::Queued {
        return Ok(metadata::response(
            &request.case_id,
            &request.run_id,
            &owner.owner.attempt_id,
            owner.state,
        ));
    }
    Ok(service
        .schedule_owned(OwnedRunSchedule {
            connection: &mut connection,
            case_root: &active.case_root,
            owner: &owner.owner,
            job: &job,
            capabilities,
            dispatch: RunTaskDispatch::Immediate {
                scope: TaskScope::case(&active.meta.id.0, &job.0),
            },
        })?
        .reference)
}
