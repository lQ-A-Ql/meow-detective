use std::sync::Arc;

use domain::structure::{canonical_identity, RunOwner, RunState};
use domain::{
    structure::RunReference,
    structure_query::{RetryRunRequest, RunRequest},
};
use persistence_sqlite::repositories::{
    structure_lifecycle_repo::StructureLifecycleRepo,
    structure_run_control_repo::{RunControlError, StructureRunControlRepo},
    structure_run_repo::StructureRunRepo,
};
use source_kernel::active_case::ActiveCase;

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
    let scope = metadata::scope(&request.scope)?;
    if let Some(reference) = resume_completed(service, active, request, &scope, &capabilities)? {
        return Ok(reference);
    }
    {
        let connection = active
            .connection()
            .map_err(|_| StructureRunControlError::SessionUnavailable)?;
        let run = metadata::run(&connection, &active.meta.id, &request.run_id)?;
        let job = metadata::job(&connection, &run.record)?;
        let controls = StructureRunControlRepo::new(&connection);
        if let Some(intent) = controls.find_retry(run.record.key(), &request.client_request_key)? {
            if intent.scope != scope {
                return Err(RunControlError::Conflict.into());
            }
            let attempt = StructureRunRepo::new(&connection)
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
            let transaction = rusqlite::Transaction::new_unchecked(
                &connection,
                rusqlite::TransactionBehavior::Immediate,
            )
            .map_err(persistence_sqlite::DbError::from)?;
            complete_attempt_metadata(&transaction, active, &intent.next)?;
            transaction
                .commit()
                .map_err(persistence_sqlite::DbError::from)?;
        } else {
            if service.tasks.is_running(&job.0) {
                return Err(StructureRunControlError::WorkerActive);
            }
            let owner = run.record.registration.owner.clone();
            let state = run.record.state;
            if state.allows_retry()
                && StructureLifecycleRepo::new(&connection)
                    .get_publication(&owner)?
                    .is_none_or(|publication| publication.status != "published")
            {
                super::worker::publish(&connection, &active.case_root, &owner, &job, state)?;
            }
            let next = next_retry_owner(&owner, &request.client_request_key)?;
            let transaction = rusqlite::Transaction::new_unchecked(
                &connection,
                rusqlite::TransactionBehavior::Immediate,
            )
            .map_err(persistence_sqlite::DbError::from)?;
            StructureRunControlRepo::new(&transaction).retry_in_transaction(
                &owner,
                state,
                &next,
                &scope,
                &request.client_request_key,
            )?;
            complete_attempt_metadata(&transaction, active, &next)?;
            transaction
                .commit()
                .map_err(persistence_sqlite::DbError::from)?;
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
    scope: &persistence_sqlite::repositories::structure_run_control_repo::RunControlScope,
    capabilities: &Arc<dyn RuntimeCapabilityPort>,
) -> Result<Option<RunReference>> {
    use persistence_sqlite::repositories::structure_run_control_repo::RunControlScope;
    let resumed = {
        let connection = active
            .connection()
            .map_err(|_| StructureRunControlError::SessionUnavailable)?;
        crate::structure_import_service::recover_pending_manifests(
            &connection,
            &active.case_root,
            &active.meta.id.0,
        )?;
        let run = metadata::run(&connection, &active.meta.id, &request.run_id)?;
        let controls = StructureRunControlRepo::new(&connection);
        if let Some(owner) =
            controls.resumed_request(run.record.key(), &request.client_request_key)?
        {
            if scope != &RunControlScope::Run {
                return Err(RunControlError::Conflict.into());
            }
            let attempt = StructureRunRepo::new(&connection)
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
            let job = metadata::job(&connection, &run.record)?;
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

fn next_retry_owner(owner: &RunOwner, client_request_key: &str) -> Result<RunOwner> {
    let identity = (&owner.key, client_request_key);
    Ok(RunOwner {
        key: owner.key.clone(),
        attempt_id: canonical_identity("structure-control-retry-attempt-v1", &identity)
            .map_err(|_| StructureRunControlError::InvalidRequest)?,
        owner_id: canonical_identity("structure-control-retry-owner-v1", &identity)
            .map_err(|_| StructureRunControlError::InvalidRequest)?,
    })
}

fn complete_attempt_metadata(
    transaction: &rusqlite::Transaction<'_>,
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
