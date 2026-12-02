use domain::structure::{
    CancellationScope, RunOwner, StructureGoalFailure, StructureGoalReport, TargetFailure,
    TargetStatus,
};
use persistence_sqlite::repositories::structure_run_control_repo::{
    RunControlScope, StructureRunControlRepo,
};
use rusqlite::Connection;

use super::super::{target_control::TargetControlError, RuntimeError};

/// Rechecks only publication metadata in the existing final Immediate transaction.
pub fn guard_goal_publication(
    connection: &Connection,
    owner: &RunOwner,
    report: &mut StructureGoalReport,
) -> Result<bool, RuntimeError> {
    if connection.is_autocommit() {
        return Err(RuntimeError::InvalidDefinition);
    }
    report.validate().map_err(|_| RuntimeError::InvalidOutput)?;
    let repository = StructureRunControlRepo::new(connection);
    let control = repository
        .snapshot(owner)
        .map_err(TargetControlError::from)?;
    let aliases = repository
        .bootstrap_aliases(owner)
        .map_err(TargetControlError::from)?;
    for result in &mut report.results {
        let cancelled = match &control.cancellation {
            None => false,
            Some(RunControlScope::Run) => true,
            Some(RunControlScope::Targets { target_ids }) => target_ids.iter().any(|id| {
                id == &result.consumer_id || aliases.get(id) == Some(&result.consumer_id)
            }),
        };
        if cancelled {
            result.status = TargetStatus::Cancelled;
            result.error = Some(StructureGoalFailure::Target {
                failure: TargetFailure::Cancelled {
                    scope: if matches!(control.cancellation, Some(RunControlScope::Run)) {
                        CancellationScope::Run
                    } else {
                        CancellationScope::Target
                    },
                },
            });
        }
    }
    report.validate().map_err(|_| RuntimeError::InvalidOutput)?;
    Ok(matches!(control.cancellation, Some(RunControlScope::Run)))
}
