use std::collections::BTreeSet;

use domain::structure::{
    ActivityState, StructureGoal, StructureGoalFailure, StructureGoalResult, TargetFailure,
    TargetStatus,
};

use super::super::RuntimeError;

pub(super) fn empty(
    consumer: &str,
    goal: StructureGoal,
    profile: Option<&str>,
) -> StructureGoalResult {
    StructureGoalResult {
        consumer_id: consumer.into(),
        goal,
        profile_id: profile.map(String::from),
        status: TargetStatus::Verified,
        work_keys: BTreeSet::new(),
        evidence_ids: BTreeSet::new(),
        error: None,
    }
}

pub(super) fn fail(
    result: &mut StructureGoalResult,
    error: StructureGoalFailure,
    status: TargetStatus,
) {
    result.status = if !result.evidence_ids.is_empty() && status != TargetStatus::Cancelled {
        TargetStatus::Partial
    } else {
        status
    };
    if result.error.is_none() {
        result.error = Some(error);
    }
}

pub(super) fn record(
    activity: &persistence_sqlite::repositories::structure_activity_repo::ActivityRecord,
    unavailable: Option<&TargetFailure>,
    result: &mut StructureGoalResult,
) -> Result<(), RuntimeError> {
    result.work_keys.insert(activity.work_key.clone());
    if let Some(failure) = unavailable {
        fail(
            result,
            StructureGoalFailure::Target {
                failure: failure.clone(),
            },
            TargetStatus::NeedsEvidence,
        );
    } else if activity.state != ActivityState::Succeeded {
        let failure = activity
            .failure
            .clone()
            .ok_or(RuntimeError::InvalidOutput)?;
        let status = failure_status(&failure);
        fail(result, StructureGoalFailure::Target { failure }, status);
    } else {
        let receipt = activity
            .output_receipt
            .as_ref()
            .ok_or(RuntimeError::InvalidOutput)?;
        result.evidence_ids.insert(receipt.clone());
    }
    Ok(())
}

pub(super) fn finish(mut result: StructureGoalResult) -> Result<StructureGoalResult, RuntimeError> {
    if result.status != TargetStatus::Cancelled
        && result.error.is_some()
        && !result.evidence_ids.is_empty()
    {
        result.status = TargetStatus::Partial;
    }
    result.validate().map_err(|_| RuntimeError::InvalidOutput)?;
    Ok(result)
}

pub(in crate::structure_runtime) fn failure_status(failure: &TargetFailure) -> TargetStatus {
    match failure {
        TargetFailure::Cancelled { .. } => TargetStatus::Cancelled,
        TargetFailure::UnsupportedFeature { .. } => TargetStatus::UnsupportedFeature,
        TargetFailure::CorruptMetadata { .. } => TargetStatus::CorruptMetadata,
        TargetFailure::Conflicted { .. } => TargetStatus::Conflicted,
        TargetFailure::MissingCapabilities { .. }
        | TargetFailure::MissingEvidence { .. }
        | TargetFailure::RequiredDependencyFailed => TargetStatus::NeedsEvidence,
        _ => TargetStatus::Failed,
    }
}
