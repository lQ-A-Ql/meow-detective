use crate::structure_runtime::RuntimeReport;
use domain::structure::{RunOwner, RunState, StructureSubmission, TargetStatus};
use persistence_sqlite::repositories::{
    source_revision_repo::SourceRevisionRepo, structure_run_input_repo::StructureRunInputRepo,
    structure_run_repo::StructureRunRepo,
};
use source_kernel::source_runtime::lease::SourcePublicationFence;

use super::StructureRunServiceError;

pub(super) fn finish_outcome(
    connection: &rusqlite::Connection,
    owner: &RunOwner,
    outcome: Result<RunState, StructureRunServiceError>,
) -> Result<RunState, StructureRunServiceError> {
    match outcome {
        Ok(state) => Ok(state),
        Err(finalization) => {
            let recovery = StructureRunRepo::new(connection).transition(
                owner,
                RunState::Running,
                RunState::Interrupted,
            );
            match recovery {
                Ok(_) => Err(finalization),
                Err(recovery) => Err(StructureRunServiceError::FinalizationRecovery {
                    finalization: Box::new(finalization),
                    recovery,
                }),
            }
        }
    }
}

pub(super) fn commit_report(
    connection: &rusqlite::Connection,
    root: &std::path::Path,
    owner: &RunOwner,
    submission: &StructureSubmission,
    report: &RuntimeReport,
    cancelled: bool,
) -> Result<RunState, StructureRunServiceError> {
    let scopes = super::completion_scopes::acquire(connection, root, owner, report)?;
    let _fence = if scopes.is_empty() {
        None
    } else {
        Some(SourcePublicationFence::for_read_scopes(
            connection, &scopes,
        )?)
    };
    let transaction =
        rusqlite::Transaction::new_unchecked(connection, rusqlite::TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
    let revisions = SourceRevisionRepo::new(&transaction);
    super::completion_scopes::validate_epochs(report)?;
    for scope in &scopes {
        scope.validate()?;
        revisions.require_current(scope.source())?;
    }
    let repository = StructureRunRepo::new(&transaction);
    for (work_key, failure) in &report.unavailable_activities {
        repository.record_activity_unavailability_in_transaction(owner, work_key, failure)?;
    }
    for result in &report.target_results {
        repository.record_target_in_transaction(owner, result)?;
    }
    let inputs = StructureRunInputRepo::new(&transaction).current_attempt_statistics(owner)?;
    let mut results = report.goal_results.clone();
    if inputs.failed > 0 && submission.targets.is_empty() {
        results.extend(
            crate::structure_runtime::goal_requirements::bootstrap_goal_report(
                &transaction,
                owner,
                submission,
            )?
            .results,
        );
    }
    let mut goals = domain::structure::StructureGoalReport::new(results)
        .map_err(|_| StructureRunServiceError::InvalidRequest)?;
    let run_cancelled = crate::structure_runtime::goal_requirements::guard_goal_publication(
        &transaction,
        owner,
        &mut goals,
    )?;
    repository.record_goal_results_in_transaction(owner, &goals)?;
    let state = classify(
        report,
        &goals.results,
        cancelled || run_cancelled,
        inputs.failed,
        submission.targets.is_empty()
            && submission
                .goals
                .contains(&domain::structure::StructureGoal::Inventory),
    )?;
    repository.transition_in_transaction(owner, RunState::Running, state)?;
    super::completion_scopes::validate_epochs(report)?;
    for scope in &scopes {
        scope.validate()?;
    }
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok(state)
}

fn classify(
    report: &RuntimeReport,
    goal_results: &[domain::structure::StructureGoalResult],
    cancelled: bool,
    failed_inputs: u64,
    automatic_inventory: bool,
) -> Result<RunState, StructureRunServiceError> {
    if cancelled {
        return Ok(RunState::Cancelled);
    }
    let mut incomplete_processing = false;
    for (key, analysis) in &report.analysis_results {
        if !report.unavailable_activities.contains_key(key)
            && analysis.processing_complete()? == Some(false)
        {
            incomplete_processing = true;
        }
    }
    let native_completed = if automatic_inventory {
        report
            .native_results
            .iter()
            .filter(|(key, result)| {
                !report.unavailable_activities.contains_key(*key)
                    && result.source_complete().is_some()
            })
            .count()
    } else {
        0
    };
    let incomplete_native = automatic_inventory
        && report
            .native_results
            .values()
            .any(|result| result.source_complete() == Some(false));
    let verified = report
        .target_results
        .iter()
        .filter(|result| result.status == TargetStatus::Verified)
        .count();
    let goals_verified = goal_results
        .iter()
        .filter(|result| {
            matches!(
                result.status,
                TargetStatus::Verified | TargetStatus::Partial
            ) && !result.evidence_ids.is_empty()
        })
        .count();
    let incomplete_goals = goal_results
        .iter()
        .any(|result| result.status != TargetStatus::Verified);
    let failed_work = !report.unavailable_activities.is_empty()
        || report.activities.iter().any(|activity| {
            matches!(
                activity.state,
                domain::structure::ActivityState::Failed
                    | domain::structure::ActivityState::Blocked
                    | domain::structure::ActivityState::Cancelled
            )
        });
    let partial = report
        .target_results
        .iter()
        .any(|result| result.status == TargetStatus::Partial);
    if (verified > 0 || native_completed > 0 || goals_verified > 0)
        && verified == report.target_results.len()
        && report.pending_bindings == 0
        && failed_inputs == 0
        && !failed_work
        && !incomplete_native
        && !incomplete_processing
        && !incomplete_goals
    {
        Ok(RunState::Succeeded)
    } else if verified > 0 || partial || native_completed > 0 || goals_verified > 0 {
        Ok(RunState::Partial)
    } else {
        Ok(RunState::Failed)
    }
}

#[cfg(test)]
#[path = "../../tests/unit/structure_run_completion.rs"]
mod tests;
