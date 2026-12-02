use domain::structure::{canonical_identity, RunOwner, RunState};
use persistence_sqlite::repositories::{
    structure_run_control_repo::{RunControlError, StructureRunControlRepo},
    structure_run_repo::StructureRunRepo,
};
use source_kernel::active_case::ActiveCase;
use transport::dto::{
    StructureRunRequestDto, StructureRunRetryRequestDto, StructureRunSubmissionResultDto,
};

use super::{metadata, Result, StructureRunControlError, StructureRunControlService};

pub(super) fn retry(
    service: &StructureRunControlService,
    active: &ActiveCase,
    request: &StructureRunRetryRequestDto,
) -> Result<StructureRunSubmissionResultDto> {
    request
        .validate()
        .map_err(|_| StructureRunControlError::InvalidRequest)?;
    let scope = metadata::scope(&request.scope)?;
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
                    &request.run_id,
                    &attempt.owner.attempt_id,
                    attempt.state,
                ));
            }
        } else {
            if service.tasks.is_running(&job.0) {
                return Err(StructureRunControlError::WorkerActive);
            }
            let owner = &run.record.registration.owner;
            let identity = (&owner.key, &request.client_request_key);
            let next = RunOwner {
                key: owner.key.clone(),
                attempt_id: canonical_identity("structure-control-retry-attempt-v1", &identity)
                    .map_err(|_| StructureRunControlError::InvalidRequest)?,
                owner_id: canonical_identity("structure-control-retry-owner-v1", &identity)
                    .map_err(|_| StructureRunControlError::InvalidRequest)?,
            };
            controls.retry(
                owner,
                run.record.state,
                &next,
                &scope,
                &request.client_request_key,
            )?;
        }
    }
    service.start(
        active,
        &StructureRunRequestDto {
            run_id: request.run_id.clone(),
        },
    )
}
