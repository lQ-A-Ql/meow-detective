use domain::{
    structure::{RunKey, RunState, StructureSubmission},
    JobId,
};
use persistence_sqlite::repositories::{
    job_repo::JobRepo,
    structure_run_control_repo::RunControlScope,
    structure_run_repo::{RunRecord, StructureRunRepo},
};
use source_kernel::active_case::ActiveCase;
use transport::dto::{
    StructureRunRequestDto, StructureRunScopeDto, StructureRunStateDto,
    StructureRunSubmissionResultDto, StructureRunSummaryDto,
};

use super::{Result, StructureRunControlError};

pub(super) fn run(
    connection: &rusqlite::Connection,
    case_id: &domain::CaseId,
    run_id: &str,
) -> Result<RunRecord> {
    let key = RunKey {
        case_id: case_id.0.clone(),
        run_id: run_id.into(),
    };
    key.validate()
        .map_err(|_| StructureRunControlError::InvalidRequest)?;
    let repository = StructureRunRepo::new(connection);
    let record = repository
        .get(&key)?
        .ok_or(StructureRunControlError::Unavailable)?;
    let owner = &record.registration.owner;
    let attempt = repository
        .get_attempt(&key, &owner.attempt_id)?
        .ok_or(StructureRunControlError::Unavailable)?;
    if attempt.owner != *owner
        || attempt.state != record.state
        || attempt.number != record.attempt_number
    {
        return Err(StructureRunControlError::Unavailable);
    }
    submission(&record)?;
    Ok(record)
}

pub(super) fn submission(record: &RunRecord) -> Result<StructureSubmission> {
    use crate::structure_run_service::{
        STRUCTURE_ENGINE_VERSION, STRUCTURE_RUN_POLICY, STRUCTURE_SUBMISSION_SCHEMA,
    };
    let registration = &record.registration;
    if registration.request.schema != STRUCTURE_SUBMISSION_SCHEMA
        || registration.engine_version != STRUCTURE_ENGINE_VERSION
        || registration.policy_version != STRUCTURE_RUN_POLICY
    {
        return Err(StructureRunControlError::InvalidRequest);
    }
    let submission: StructureSubmission =
        serde_json::from_value(registration.request.payload.clone())
            .map_err(|_| StructureRunControlError::InvalidRequest)?;
    if submission.case_id != registration.owner.key.case_id
        || submission
            .fingerprint()
            .map_err(|_| StructureRunControlError::InvalidRequest)?
            != registration.request.request_sha256
    {
        return Err(StructureRunControlError::InvalidRequest);
    }
    Ok(submission)
}

pub(super) fn job(connection: &rusqlite::Connection, record: &RunRecord) -> Result<JobId> {
    let job = JobId(
        record
            .registration
            .job_id
            .clone()
            .ok_or(StructureRunControlError::JobBinding)?,
    );
    if JobRepo::new(connection).find_by_id(&job)?.is_none() {
        return Err(StructureRunControlError::JobBinding);
    }
    Ok(job)
}

pub(super) fn scope(scope: &StructureRunScopeDto) -> Result<RunControlScope> {
    scope
        .validate()
        .map_err(|_| StructureRunControlError::InvalidRequest)?;
    Ok(match scope {
        StructureRunScopeDto::Run {} => RunControlScope::Run,
        StructureRunScopeDto::Targets { target_ids } => RunControlScope::Targets {
            target_ids: target_ids.iter().cloned().collect(),
        },
    })
}

pub(super) fn response(
    run_id: &str,
    attempt_id: &str,
    state: RunState,
) -> StructureRunSubmissionResultDto {
    StructureRunSubmissionResultDto {
        run_id: run_id.into(),
        attempt_id: attempt_id.into(),
        state: match state {
            RunState::Queued => StructureRunStateDto::Queued,
            RunState::Running => StructureRunStateDto::Running,
            RunState::Succeeded => StructureRunStateDto::Succeeded,
            RunState::Partial => StructureRunStateDto::Partial,
            RunState::Failed => StructureRunStateDto::Failed,
            RunState::Cancelled => StructureRunStateDto::Cancelled,
            RunState::Interrupted => StructureRunStateDto::Interrupted,
        },
    }
}

pub(super) fn summary(active: &ActiveCase, run_id: String) -> Result<StructureRunSummaryDto> {
    Ok(
        crate::structure_run_query_service::StructureRunQueryService::new()
            .get_run(active, &StructureRunRequestDto { run_id })?,
    )
}
