use domain::{
    structure::{RunReference, RunState},
    structure_query::RetryRunRequest,
};
use persistence_sqlite::repositories::{
    StructureLifecycleRepo, StructureRunControlRepo, StructureRunRepo,
};
use source_kernel::source_db::ActiveCase;

use super::{
    metadata, recovery_failure, Result, StructureRunControlError, StructureRunControlService,
};

/// A successful execution with an unpublished projection retries that projection,
/// retaining its exact attempt, Run and Job rather than inventing new evidence.
pub(super) fn retry_publication(
    service: &StructureRunControlService,
    active: &ActiveCase,
    request: &RetryRunRequest,
) -> Result<Option<RunReference>> {
    let mut connection = active
        .write_session()
        .map_err(|_| StructureRunControlError::SessionUnavailable)?;
    let run = metadata::run(&*connection, &active.meta.id, &request.run_id)?;
    if run.record.state != RunState::Succeeded {
        return Ok(None);
    }
    let owner = &run.record.registration.owner;
    let publication = StructureLifecycleRepo::new(&*connection).get_publication(owner)?;
    let failure = StructureRunRepo::new(&*connection).recovery_failure(owner)?;
    let controls = StructureRunControlRepo::new(&*connection);
    if controls
        .find_retry(&owner.key, &request.client_request_key)?
        .is_some_and(|intent| intent.previous_state == RunState::Succeeded)
    {
        return Err(persistence_sqlite::repositories::RunControlError::Conflict.into());
    }
    let replay = controls.publication_retry_request(&owner.key, &request.client_request_key)?;
    let published = publication.is_some_and(|value| value.status == "published");
    if failure
        .as_ref()
        .is_none_or(|value| value.stage != domain::structure::RunRecoveryStage::Publication)
        && replay.as_ref() != Some(owner)
    {
        return Ok(None);
    }
    if request.scope != domain::structure_query::RunScope::Run {
        return Err(StructureRunControlError::InvalidRequest);
    }
    let job = metadata::job(&*connection, &run.record)?;
    if service.tasks.is_running(&job.0) {
        return Err(StructureRunControlError::WorkerActive);
    }
    if !published {
        StructureRunControlRepo::new(&*connection)
            .bind_publication_retry(owner, &request.client_request_key)?;
    }
    if published {
        return Ok(Some(metadata::response(
            &request.case_id,
            &request.run_id,
            &owner.attempt_id,
            run.record.state,
        )));
    }
    if !recovery_failure::publish_or_record(
        &mut connection,
        &active.case_root,
        owner,
        &job,
        run.record.state,
    )? {
        let failure = StructureRunRepo::new(&*connection)
            .recovery_failure(owner)?
            .ok_or(StructureRunControlError::Unavailable)?;
        return Err(StructureRunControlError::Recovery(failure));
    }
    Ok(Some(metadata::response(
        &request.case_id,
        &request.run_id,
        &owner.attempt_id,
        run.record.state,
    )))
}
