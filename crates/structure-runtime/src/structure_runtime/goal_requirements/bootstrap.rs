use std::collections::BTreeSet;

use domain::structure::{
    RunOwner, StructureBootstrapResult, StructureGoal, StructureGoalFailure, StructureGoalReport,
    StructureInputRef, StructureSubmission,
};
use persistence_sqlite::repositories::structure_run_input_repo::StructureRunInputRepo;
use rusqlite::Connection;

use super::super::RuntimeError;
use super::{outputs, validate_analysis_profiles};

/// Produces failure metadata from this attempt's actual bootstrap records, with no content view.
pub fn bootstrap_goal_report(
    connection: &Connection,
    owner: &RunOwner,
    submission: &StructureSubmission,
) -> Result<StructureGoalReport, RuntimeError> {
    validate_analysis_profiles(&submission.goals, &submission.analysis_profiles)?;
    let required =
        persistence_sqlite::repositories::structure_run_control_repo::StructureRunControlRepo::new(
            connection,
        )
        .required_input_source_ids(owner)
        .map_err(super::super::target_control::TargetControlError::from)?;
    let mut results = Vec::new();
    for input in &submission.inputs {
        let StructureInputRef::Intake { intake } = input else {
            continue;
        };
        if !required.contains(&intake.source_id) {
            continue;
        }
        let record = StructureRunInputRepo::new(connection)
            .find(owner, &intake.ticket_id)
            .map_err(|error| RuntimeError::Io(std::io::Error::other(error)))?
            .ok_or(RuntimeError::InvalidOutput)?;
        let StructureBootstrapResult::Failed { failure, .. } = record.result else {
            return Err(RuntimeError::InvalidDefinition);
        };
        for &goal in &submission.goals {
            let profiles = if goal == StructureGoal::Analyze {
                submission
                    .analysis_profiles
                    .iter()
                    .map(|profile| Some(profile.as_str()))
                    .collect()
            } else {
                vec![None]
            };
            for profile in profiles {
                let mut result = outputs::empty(&record.definition.input_subject_id, goal, profile);
                result.work_keys = BTreeSet::from([record.work_key.clone()]);
                outputs::fail(
                    &mut result,
                    StructureGoalFailure::Target {
                        failure: failure.clone(),
                    },
                    outputs::failure_status(&failure),
                );
                results.push(outputs::finish(result)?);
            }
        }
    }
    if results.is_empty() {
        return Err(RuntimeError::InvalidDefinition);
    }
    StructureGoalReport::new(results).map_err(|_| RuntimeError::InvalidOutput)
}
