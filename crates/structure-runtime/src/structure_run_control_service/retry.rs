use std::sync::Arc;

use domain::structure::{canonical_identity, RunOwner, RunState};
use domain::{
    structure::RunReference,
    structure_query::{RetryRunRequest, RunRequest},
};
use persistence_sqlite::repositories::RunControlError;
use persistence_sqlite::repositories::StructureLifecycleRepo;
use persistence_sqlite::repositories::StructureRunControlRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use persistence_sqlite::CaseWriteTx;
use source_kernel::source_db::ActiveCase;

use crate::structure_runtime::RuntimeCapabilityPort;

use super::{metadata, Result, StructureRunControlError, StructureRunControlService};

pub(super) fn retry(
    service: &StructureRunControlService,
    active: &ActiveCase,
    request: &RetryRunRequest,
    capabilities: Arc<dyn RuntimeCapabilityPort>,
) -> Result<RunReference> {
    request
        .validate()
        .map_err(|_| StructureRunControlError::InvalidRequest)?;
    if request.case_id != active.meta.id.0 {
        return Err(StructureRunControlError::Unavailable);
    }
    if let Some(previous_attempt) = &request.regenerate_attempt_id {
        return super::regeneration::regenerate(
            service,
            active,
            request,
            previous_attempt,
            capabilities,
        );
    }
    let scope = metadata::scope(&request.scope)?;
    if let Some(reference) = super::retry_publication::retry_publication(service, active, request)?
    {
        return Ok(reference);
    }
    if let Some(reference) = resume_completed(service, active, request, &scope, &capabilities)? {
        return Ok(reference);
    }
    {
        let mut connection = active
            .write_session()
            .map_err(|_| StructureRunControlError::SessionUnavailable)?;
        let run = metadata::run(&*connection, &active.meta.id, &request.run_id)?;
        let job = metadata::job(&*connection, &run.record)?;
        let controls = StructureRunControlRepo::new(&*connection);
        if let Some(intent) = controls.find_retry(run.record.key(), &request.client_request_key)? {
            if intent.scope != scope || intent.previous_state == RunState::Succeeded {
                return Err(RunControlError::Conflict.into());
            }
            let attempt = StructureRunRepo::new(&*connection)
                .get_attempt(run.record.key(), &intent.next.attempt_id)?
                .ok_or(StructureRunControlError::Unavailable)?;
            if attempt.owner != intent.next {
                return Err(StructureRunControlError::Unavailable);
            }
            if run.record.registration.owner != intent.next || attempt.state != RunState::Queued {
                return Ok(metadata::response(
                    &request.case_id,
                    &request.run_id,
                    &attempt.owner.attempt_id,
                    attempt.state,
                ));
            }
            connection.with_immediate_tx(|transaction| {
                complete_attempt_metadata(transaction, active, &intent.next)
            })?;
        } else {
            if service.tasks.is_running(&job.0) {
                return Err(StructureRunControlError::WorkerActive);
            }
            let owner = run.record.registration.owner.clone();
            let state = run.record.state;
            if state.allows_retry()
                && StructureRunRepo::new(&*connection)
                    .recovery_failure(&owner)?
                    .is_none()
                && StructureLifecycleRepo::new(&*connection)
                    .get_publication(&owner)?
                    .is_none_or(|publication| publication.status != "published")
            {
                super::worker::publish(&mut connection, &active.case_root, &owner, &job, state)?;
            }
            let next = next_retry_owner(&owner, &request.client_request_key)?;
            connection.with_immediate_tx(|transaction| -> Result<()> {
                StructureRunControlRepo::new(transaction).retry_in_transaction(
                    &owner,
                    state,
                    &next,
                    &scope,
                    &request.client_request_key,
                )?;
                complete_attempt_metadata(transaction, active, &next)?;
                Ok(())
            })?;
        }
    }
    super::start::start_with_capabilities(
        service,
        active,
        &RunRequest {
            case_id: request.case_id.clone(),
            run_id: request.run_id.clone(),
        },
        capabilities,
    )
}

fn resume_completed(
    service: &StructureRunControlService,
    active: &ActiveCase,
    request: &RetryRunRequest,
    scope: &persistence_sqlite::repositories::RunControlScope,
    capabilities: &Arc<dyn RuntimeCapabilityPort>,
) -> Result<Option<RunReference>> {
    use persistence_sqlite::repositories::RunControlScope;
    let resumed = {
        let connection = active
            .write_session()
            .map_err(|_| StructureRunControlError::SessionUnavailable)?;
        let run = metadata::run(&*connection, &active.meta.id, &request.run_id)?;
        if StructureRunRepo::new(&*connection)
            .recovery_failure(&run.record.registration.owner)?
            .is_some()
        {
            return Ok(None);
        }
        crate::structure_import_service::recover_run_manifest(
            &*connection,
            &active.case_root,
            run.record.key(),
        )?;
        let controls = StructureRunControlRepo::new(&*connection);
        if let Some(owner) =
            controls.resumed_request(run.record.key(), &request.client_request_key)?
        {
            if scope != &RunControlScope::Run {
                return Err(RunControlError::Conflict.into());
            }
            let attempt = StructureRunRepo::new(&*connection)
                .get_attempt(&owner.key, &owner.attempt_id)?
                .ok_or(StructureRunControlError::Unavailable)?;
            if run.record.registration.owner != owner || attempt.state != RunState::Queued {
                return Ok(Some(metadata::response(
                    &request.case_id,
                    &request.run_id,
                    &owner.attempt_id,
                    attempt.state,
                )));
            }
            true
        } else if scope == &RunControlScope::Run
            && run.record.state == RunState::Interrupted
            && controls
                .find_retry(run.record.key(), &request.client_request_key)?
                .is_none()
        {
            let job = metadata::job(&*connection, &run.record)?;
            if service.tasks.is_running(&job.0) {
                return Err(StructureRunControlError::WorkerActive);
            }
            controls
                .resume_completed(&run.record.registration.owner, &request.client_request_key)?
        } else {
            false
        }
    };
    if !resumed {
        return Ok(None);
    }
    super::start::start_with_capabilities(
        service,
        active,
        &RunRequest {
            case_id: request.case_id.clone(),
            run_id: request.run_id.clone(),
        },
        Arc::clone(capabilities),
    )
    .map(Some)
}

pub(super) fn next_retry_owner(owner: &RunOwner, client_request_key: &str) -> Result<RunOwner> {
    let identity = (&owner.key, client_request_key);
    Ok(RunOwner {
        key: owner.key.clone(),
        attempt_id: canonical_identity("structure-control-retry-attempt-v1", &identity)
            .map_err(|_| StructureRunControlError::InvalidRequest)?,
        owner_id: canonical_identity("structure-control-retry-owner-v1", &identity)
            .map_err(|_| StructureRunControlError::InvalidRequest)?,
    })
}

pub(super) fn complete_attempt_metadata(
    transaction: &CaseWriteTx<'_>,
    active: &ActiveCase,
    owner: &RunOwner,
) -> Result<()> {
    let run = metadata::run(transaction, &active.meta.id, &owner.key.run_id)?;
    if run.record.registration.owner != *owner || run.record.state != RunState::Queued {
        return Err(StructureRunControlError::Unavailable);
    }
    let prepared = crate::structure_runtime::target_control::prepare_attempt_selection_for_run(
        transaction,
        owner,
        &run,
    )
    .map_err(|_| StructureRunControlError::InvalidRequest)?;
    StructureRunControlRepo::new(transaction)
        .record_attempt_selection_in_transaction(owner, &prepared.selection)?;
    if let Some(binding) = StructureLifecycleRepo::new(transaction)
        .find_evidence_task_for_run(&owner.key.case_id, &owner.key.run_id)?
    {
        StructureLifecycleRepo::new(transaction).bind_evidence_task(owner, &binding.task_id)?;
    }
    Ok(())
}
