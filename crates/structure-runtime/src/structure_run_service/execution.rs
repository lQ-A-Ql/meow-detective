use std::sync::atomic::Ordering;

use domain::structure::{RunState, StructureInputRef, StructureSubmission};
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
    let submission = submission_from_record(&stored.registration)?;
    if execution.cancel.load(Ordering::Acquire) {
        let started = std::time::Instant::now();
        repository.transition(owner, RunState::Queued, RunState::Cancelled)?;
        return super::import_recording::finish(
            &execution,
            &submission,
            stored.registration.job_id.as_deref(),
            started,
            Ok(RunState::Cancelled),
        );
    }
    let selection = crate::structure_runtime::target_control::prepare_attempt_selection(
        execution.connection,
        owner,
        &submission,
    )?;
    persistence_sqlite::repositories::structure_run_control_repo::StructureRunControlRepo::new(
        execution.connection,
    )
    .record_attempt_selection(owner, &selection)
    .map_err(crate::structure_runtime::target_control::TargetControlError::from)
    .map_err(crate::structure_runtime::RuntimeError::from)?;
    let resources =
        crate::structure_runtime::run_resources::RunResources::new(&submission.resource_policy)
            .map_err(crate::structure_runtime::RuntimeError::from)?;
    let _resource_scope = resources.enter();
    let content = if submission
        .inputs
        .iter()
        .all(|input| matches!(input, StructureInputRef::Registered { .. }))
    {
        Some(super::content::prepare(
            &execution,
            submission.bind_captures(&[])?,
            &submission,
        )?)
    } else {
        None
    };
    repository.transition(owner, RunState::Queued, RunState::Running)?;
    let started = std::time::Instant::now();
    let outcome = match content {
        Some(content) => super::content::execute(&execution, content),
        None => execute_submission(&execution, &submission),
    };
    let outcome = super::completion::finish_outcome(execution.connection, owner, outcome);
    super::import_recording::finish(
        &execution,
        &submission,
        stored.registration.job_id.as_deref(),
        started,
        outcome,
    )
}

fn execute_submission(
    execution: &StructureRunExecution<'_>,
    submission: &StructureSubmission,
) -> Result<RunState, StructureRunServiceError> {
    let captures = super::bootstrap::execute_inputs(execution, submission)?;
    if captures.is_empty() {
        return finish_bootstrap(execution, submission);
    }
    let request = super::content::request(submission, captures);
    let content = super::content::prepare(execution, request, submission)?;
    super::content::execute(execution, content)
}

fn finish_bootstrap(
    execution: &StructureRunExecution<'_>,
    submission: &StructureSubmission,
) -> Result<RunState, StructureRunServiceError> {
    let cancelled = execution.cancel.load(Ordering::Acquire);
    let transaction = rusqlite::Transaction::new_unchecked(
        execution.connection,
        rusqlite::TransactionBehavior::Immediate,
    )
    .map_err(persistence_sqlite::DbError::from)?;
    let repository = StructureRunRepo::new(&transaction);
    let state = if cancelled {
        RunState::Cancelled
    } else {
        let report = crate::structure_runtime::goal_requirements::bootstrap_goal_report(
            &transaction,
            execution.owner,
            submission,
        )?;
        repository.record_goal_results_in_transaction(execution.owner, &report)?;
        RunState::Failed
    };
    repository.transition_in_transaction(execution.owner, RunState::Running, state)?;
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok(state)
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
    Ok(submission)
}
