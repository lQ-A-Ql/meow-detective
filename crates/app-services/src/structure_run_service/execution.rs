use std::sync::atomic::Ordering;

use domain::structure::{RunState, StructureGoal, StructureInputRef, StructureSubmission};
use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;

use super::{
    StructureRunExecution, StructureRunServiceError, STRUCTURE_ENGINE_VERSION,
    STRUCTURE_RUN_POLICY, STRUCTURE_SUBMISSION_SCHEMA,
};

pub fn execute_structure_run(
    execution: StructureRunExecution<'_>,
) -> Result<RunState, StructureRunServiceError> {
    let owner = execution.owner;
    if owner.key.case_id != execution.active_case_id.0 {
        return Err(StructureRunServiceError::CaseMismatch);
    }
    let repository = StructureRunRepo::new(execution.connection);
    let stored = repository
        .get(&owner.key)?
        .ok_or(StructureRunServiceError::InvalidRequest)?;
    if stored.registration.owner != *owner || stored.state != RunState::Queued {
        return Err(StructureRunServiceError::NotQueued);
    }
    if execution.cancel.load(Ordering::Acquire) {
        repository.transition(owner, RunState::Queued, RunState::Cancelled)?;
        return Ok(RunState::Cancelled);
    }
    let submission = submission_from_record(&stored.registration)?;
    let content = if submission
        .inputs
        .iter()
        .all(|input| matches!(input, StructureInputRef::Registered { .. }))
    {
        Some(super::content::prepare(
            &execution,
            submission.bind_captures(&[])?,
        )?)
    } else {
        None
    };
    repository.transition(owner, RunState::Queued, RunState::Running)?;
    let outcome = match content {
        Some(content) => super::content::execute(&execution, content),
        None => execute_submission(&execution, &submission),
    };
    super::completion::finish_outcome(execution.connection, owner, outcome)
}

fn execute_submission(
    execution: &StructureRunExecution<'_>,
    submission: &StructureSubmission,
) -> Result<RunState, StructureRunServiceError> {
    let captures = super::bootstrap::execute_inputs(execution, submission)?;
    if captures.is_empty() {
        let state = if execution.cancel.load(Ordering::Acquire) {
            RunState::Cancelled
        } else {
            RunState::Failed
        };
        StructureRunRepo::new(execution.connection).transition(
            execution.owner,
            RunState::Running,
            state,
        )?;
        return Ok(state);
    }
    let request = super::content::request(submission, captures);
    let content = super::content::prepare(execution, request)?;
    super::content::execute(execution, content)
}

fn submission_from_record(
    registration: &persistence_sqlite::repositories::structure_run_repo::RunRegistration,
) -> Result<StructureSubmission, StructureRunServiceError> {
    if registration.request.schema != STRUCTURE_SUBMISSION_SCHEMA
        || registration.engine_version != STRUCTURE_ENGINE_VERSION
        || registration.policy_version != STRUCTURE_RUN_POLICY
    {
        return Err(StructureRunServiceError::InvalidRequest);
    }
    let submission: StructureSubmission =
        serde_json::from_value(registration.request.payload.clone())?;
    if submission.fingerprint()? != registration.request.request_sha256 {
        return Err(StructureRunServiceError::InvalidRequest);
    }
    if submission.goals.iter().any(|goal| {
        !matches!(
            goal,
            StructureGoal::Inventory | StructureGoal::RangeRead | StructureGoal::DeepVerify
        )
    }) {
        return Err(StructureRunServiceError::UnsupportedOperation);
    }
    Ok(submission)
}
