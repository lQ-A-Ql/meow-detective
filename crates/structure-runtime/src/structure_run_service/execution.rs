use std::sync::{atomic::Ordering, Arc};

use domain::structure::{RunState, StructureInputRef, StructureSubmission};
use persistence_sqlite::repositories::structure_run_repo::StructureRunRepo;

use super::{StructureRunExecution, StructureRunServiceError, ValidatedRun};

pub fn execute_structure_run(
    execution: StructureRunExecution<'_>,
) -> Result<RunState, StructureRunServiceError> {
    let owner = execution.owner;
    if owner.key.case_id != execution.active_case_id.0 {
        return Err(StructureRunServiceError::CaseMismatch);
    }
    let run = ValidatedRun::load(execution.connection, &owner.key)?;
    run.require_queued(owner)?;
    execute_validated_run(execution, &run)
}

pub(crate) fn execute_validated_run(
    execution: StructureRunExecution<'_>,
    run: &ValidatedRun,
) -> Result<RunState, StructureRunServiceError> {
    let owner = execution.owner;
    let repository = StructureRunRepo::new(execution.connection);
    let submission = &run.submission;
    let selection = crate::structure_runtime::target_control::prepare_attempt_selection_for_run(
        execution.connection,
        owner,
        run,
    )?;
    persistence_sqlite::repositories::structure_run_control_repo::StructureRunControlRepo::new(
        execution.connection,
    )
    .record_attempt_selection(owner, &selection)?;
    if execution.cancel.load(Ordering::Acquire) {
        let started = std::time::Instant::now();
        repository.transition(owner, RunState::Queued, RunState::Cancelled)?;
        return super::import_recording::finish(
            &execution,
            submission,
            run.record.registration.job_id.as_deref(),
            started,
            Ok(RunState::Cancelled),
        );
    }
    let resources = Arc::new(
        crate::structure_runtime::run_resources::RunResources::new(&submission.resource_policy)
            .map_err(crate::structure_runtime::RuntimeError::from)?,
    );
    let _resource_scope = resources.enter();
    let content = if submission
        .inputs
        .iter()
        .all(|input| matches!(input, StructureInputRef::Registered { .. }))
    {
        Some(super::content::prepare(
            &execution,
            submission.bind_captures(&[])?,
            run,
        )?)
    } else {
        None
    };
    repository.transition(owner, RunState::Queued, RunState::Running)?;
    let started = std::time::Instant::now();
    let outcome = match content {
        Some(content) => super::content::execute(&execution, content, run, Arc::clone(&resources)),
        None => execute_submission(&execution, run, Arc::clone(&resources)),
    };
    let outcome = super::completion::finish_outcome(execution.connection, owner, outcome);
    super::import_recording::finish(
        &execution,
        submission,
        run.record.registration.job_id.as_deref(),
        started,
        outcome,
    )
}

fn execute_submission(
    execution: &StructureRunExecution<'_>,
    run: &ValidatedRun,
    resources: Arc<crate::structure_runtime::run_resources::RunResources>,
) -> Result<RunState, StructureRunServiceError> {
    let submission = &run.submission;
    let captures = super::bootstrap::execute_inputs(execution, run)?;
    if captures.is_empty() {
        return finish_bootstrap(execution, submission);
    }
    let request = super::content::request(submission, captures);
    let content = super::content::prepare(execution, request, run)?;
    super::content::execute(execution, content, run, resources)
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
