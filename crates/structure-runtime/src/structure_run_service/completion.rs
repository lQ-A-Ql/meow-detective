use crate::structure_runtime::{NativeActivityResult, NativeCephResult, RuntimeReport};
use domain::structure::{RunOwner, RunState, StructureSubmission, TargetStatus};
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StructureRunInputRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use source_kernel::source_runtime::SourcePublicationFence;

use super::StructureRunServiceError;

pub(super) fn finish_outcome(
    connection: &mut persistence_sqlite::CaseWriteSession,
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
    connection: &mut persistence_sqlite::CaseWriteSession,
    owner: &RunOwner,
    submission: &StructureSubmission,
    report: &RuntimeReport,
    cancelled: bool,
) -> Result<RunState, StructureRunServiceError> {
    let scopes = super::completion_scopes::selected(report);
    let operation = |connection: &mut persistence_sqlite::CaseWriteSession| {
        connection.with_immediate_tx(|transaction| {
            if scopes.is_empty() {
                super::completion_scopes::require_failure_only(
                    transaction,
                    owner,
                    submission,
                    report,
                )?;
            }
            let revisions = SourceRevisionRepo::new(&transaction);
            for scope in &scopes {
                scope.validate()?;
                revisions.require_current(scope.source())?;
            }
            let repository = StructureRunRepo::new(&transaction);
            if !cancelled {
                publish_inventory(transaction, owner, report)?;
            }
            for (work_key, failure) in &report.unavailable_activities {
                repository
                    .record_activity_unavailability_in_transaction(owner, work_key, failure)?;
            }
            for result in &report.target_results {
                repository.record_target_in_transaction(owner, result)?;
            }
            let inputs =
                StructureRunInputRepo::new(&transaction).current_attempt_statistics(owner)?;
            let mut results = report.goal_results.clone();
            if inputs.failed > 0 && submission.targets.is_empty() {
                results.extend(
                    crate::structure_runtime::goal_requirements::bootstrap_goal_report(
                        transaction,
                        owner,
                        submission,
                    )?
                    .results,
                );
            }
            let mut goals = domain::structure::StructureGoalReport::new(results)
                .map_err(|_| StructureRunServiceError::InvalidRequest)?;
            let run_cancelled =
                crate::structure_runtime::goal_requirements::guard_goal_publication(
                    transaction,
                    owner,
                    &mut goals,
                )?;
            repository.record_goal_results_in_transaction(owner, &goals)?;
            let mut state = classify(
                report,
                &goals.results,
                cancelled || run_cancelled,
                inputs.failed,
                submission.targets.is_empty()
                    && submission
                        .goals
                        .contains(&domain::structure::StructureGoal::Inventory),
            )?;
            if submission
                .version_selection
                .storage()
                .is_some_and(|selection| {
                    matches!(
                        selection.publication,
                        domain::structure::StoragePublication::Selected(_)
                    )
                })
                && state != RunState::Cancelled
                && !report
                    .native_results
                    .values()
                    .any(|native| native.is_derived_source())
            {
                state = RunState::Failed;
            }
            if scopes.is_empty() && !matches!(state, RunState::Failed | RunState::Cancelled) {
                return Err(StructureRunServiceError::InvalidRequest);
            }
            repository.transition_in_transaction(owner, RunState::Running, state)?;
            for scope in &scopes {
                scope.validate()?;
            }
            Ok(state)
        })
    };
    if scopes.is_empty() {
        operation(connection)
    } else {
        SourcePublicationFence::with_case_guards(connection, scopes.clone(), operation)
    }
}

fn publish_inventory(
    transaction: &persistence_sqlite::CaseWriteTx<'_>,
    owner: &RunOwner,
    report: &RuntimeReport,
) -> Result<(), StructureRunServiceError> {
    persistence_sqlite::repositories::StorageObjectRepo::new(transaction)
        .record_candidates(owner)?;
    let outputs = report
        .native_results
        .values()
        .filter(|native| {
            native.is_derived_source()
                || matches!(
                    native,
                    NativeActivityResult::Ceph(NativeCephResult::CephFs { .. })
                )
        })
        .map(|native| native.source_capture().source.source_id.as_str())
        .collect::<Vec<_>>();
    if !outputs.is_empty() {
        persistence_sqlite::repositories::TopologyProjectionRepo::new(transaction)
            .refresh_storage_relations(&owner.key.case_id, &outputs)?;
    }
    Ok(())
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
    let failed_work = !report.unavailable_activities.is_empty() || report.failed_activity_count > 0;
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
