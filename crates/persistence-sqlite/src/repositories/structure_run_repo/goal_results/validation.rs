use std::collections::BTreeSet;

use domain::structure::{
    RunOwner, StructureGoal, StructureGoalReport, StructureGoalResult, StructureSubmission,
    TargetStatus,
};

use crate::repositories::structure_run_control_repo::{RunControlScope, StructureRunControlRepo};

use super::super::{RunEvent, RunRepoError, RunRepoResult, StructureRunRepo};

pub(super) fn validate<M: crate::CaseAccessMode>(
    repository: &StructureRunRepo<'_, M>,
    owner: &RunOwner,
    report: &StructureGoalReport,
) -> RunRepoResult<()> {
    let record = repository.get(&owner.key)?.ok_or(RunRepoError::NotFound)?;
    let submission: StructureSubmission =
        serde_json::from_value(record.registration.request.payload)?;
    let request_id = submission
        .identity()
        .map_err(|_| RunRepoError::Invalid("goal request identity"))?;
    require_declared(&submission, &report.results)?;
    for result in &report.results {
        if !submission.goals.contains(&result.goal)
            || result
                .profile_id
                .as_ref()
                .is_some_and(|profile| !submission.analysis_profiles.contains(profile))
        {
            return Err(RunRepoError::Invalid("goal was not requested"));
        }
        if result.consumer_id != request_id {
            StructureRunControlRepo::<M>::from_conn(repository.conn)
                .validate_request_scope(
                    owner,
                    &RunControlScope::Targets {
                        target_ids: BTreeSet::from([result.consumer_id.clone()]),
                    },
                )
                .map_err(|error| error.into_run_error())?;
        }
    }
    Ok(())
}

pub(super) fn require_declared(
    submission: &StructureSubmission,
    results: &[StructureGoalResult],
) -> RunRepoResult<()> {
    for &goal in &submission.goals {
        if goal == StructureGoal::Analyze {
            for profile in &submission.analysis_profiles {
                if !results.iter().any(|result| {
                    result.goal == goal && result.profile_id.as_ref() == Some(profile)
                }) {
                    return Err(RunRepoError::Invalid("declared analysis has no result"));
                }
            }
        } else if !results.iter().any(|result| result.goal == goal) {
            return Err(RunRepoError::Invalid("declared goal has no result"));
        }
    }
    Ok(())
}

pub(super) fn supports<M: crate::CaseAccessMode>(
    repository: &StructureRunRepo<'_, M>,
    owner: &RunOwner,
    result: &StructureGoalResult,
) -> RunRepoResult<Vec<RunEvent>> {
    let mut receipts = BTreeSet::new();
    let mut supports = Vec::new();
    for key in &result.work_keys {
        let activity = repository
            .get_activity(&owner.key, &owner.attempt_id, key)?
            .ok_or(RunRepoError::Invalid("goal activity binding"))?;
        let record = &activity.registration.activity;
        if result.status == TargetStatus::Verified
            && record.state != domain::structure::ActivityState::Succeeded
        {
            return Err(RunRepoError::Invalid("goal references unfinished activity"));
        }
        if result.goal == StructureGoal::Analyze
            && activity.registration.definition.get("kind").is_none()
        {
            let adapter = activity
                .registration
                .definition
                .pointer("/work/adapterId")
                .and_then(serde_json::Value::as_str)
                .ok_or(RunRepoError::Invalid("goal adapter"))?;
            let default_metadata = result.profile_id.as_deref() == Some("native-import")
                && matches!(
                    adapter,
                    "ceph-osd-metadata" | "cephfs-namespace" | "kubernetes-metadata"
                );
            if adapter != "native-processing"
                && Some(adapter) != result.profile_id.as_deref()
                && !default_metadata
            {
                return Err(RunRepoError::Invalid("goal profile producer"));
            }
        }
        if record.state == domain::structure::ActivityState::Succeeded {
            if let Some(receipt) = &record.output_receipt {
                receipts.insert(receipt.clone());
            }
        }
        supports.push(RunEvent::GoalSupportRecorded {
            consumer_id: result.consumer_id.clone(),
            goal: result.goal,
            profile_id: result.profile_id.clone(),
            work_key: key.clone(),
            evidence_id: record
                .output_receipt
                .as_ref()
                .filter(|receipt| result.evidence_ids.contains(*receipt))
                .cloned(),
        });
    }
    if !result.evidence_ids.is_subset(&receipts) {
        return Err(RunRepoError::Invalid("goal receipt binding"));
    }
    Ok(supports)
}
