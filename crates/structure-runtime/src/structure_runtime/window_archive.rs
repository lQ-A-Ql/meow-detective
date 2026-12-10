use std::collections::BTreeMap;

use domain::structure::{StructureGoalResult, TargetFailure, TargetResult};
use persistence_sqlite::repositories::structure_run_repo::{RunPageRequest, StructureRunRepo};
use serde::{Deserialize, Serialize};

use super::{RuntimeError, RuntimeReport, RuntimeStart};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct WindowOutput {
    pub goals: Vec<StructureGoalResult>,
    pub targets: Vec<TargetResult>,
    pub unavailable: BTreeMap<String, TargetFailure>,
}

pub(super) fn persist(
    start: &RuntimeStart<'_>,
    key: &str,
    output: &WindowOutput,
    guards: Vec<source_kernel::source_runtime::publication_guard::SourcePublicationGuard>,
) -> Result<(), RuntimeError> {
    let payload = serde_json::to_value(output)?;
    super::analysis::validate_output_budget(&payload, start.request.resource_policy.page_bytes)?;
    let _fence = if guards.is_empty() {
        None
    } else {
        Some(
            source_kernel::source_runtime::lease::SourcePublicationFence::for_guards(
                start.connection,
                guards,
            )
            .map_err(super::proof_state::classify)?,
        )
    };
    let transaction = rusqlite::Transaction::new_unchecked(
        start.connection,
        rusqlite::TransactionBehavior::Immediate,
    )
    .map_err(persistence_sqlite::DbError::from)?;
    let repository = StructureRunRepo::new(&transaction);
    repository.record_window_output_in_transaction(start.owner, key, &payload)?;
    for (key, failure) in &output.unavailable {
        repository.record_activity_unavailability_in_transaction(start.owner, key, failure)?;
    }
    transaction
        .commit()
        .map_err(persistence_sqlite::DbError::from)?;
    Ok(())
}

pub(super) fn restore(
    start: &RuntimeStart<'_>,
    capabilities: &super::frontier::CapabilityIndex,
    report: &mut RuntimeReport,
) -> Result<(), RuntimeError> {
    let repository = StructureRunRepo::new(start.connection);
    let mut cursor = None;
    loop {
        let page = repository.list_window_outputs(
            &start.owner.key,
            &start.owner.attempt_id,
            RunPageRequest {
                limit: start.request.resource_policy.page_rows.min(512) as u16,
                max_bytes: start
                    .request
                    .resource_policy
                    .page_bytes
                    .min(4 * 1024 * 1024) as u32,
                cursor,
            },
        )?;
        for output in page.entries {
            let output: WindowOutput = serde_json::from_value(output)?;
            for target in output.targets {
                merge_target(&mut report.target_results, target);
            }
            for goal in output.goals {
                merge_goal(&mut report.goal_results, goal);
            }
            report.unavailable_activities.extend(output.unavailable);
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    let mut targets = std::mem::take(&mut report.target_results)
        .into_iter()
        .map(|target| (target.target_id.clone(), target))
        .collect();
    super::report_targets::complete(start, capabilities, &mut targets)?;
    report.target_results = targets.into_values().collect();
    Ok(())
}

fn merge_target(results: &mut Vec<TargetResult>, target: TargetResult) {
    if let Some(current) = results
        .iter_mut()
        .find(|current| current.target_id == target.target_id)
    {
        if matches!(
            current.error,
            Some(TargetFailure::MissingCapabilities { .. } | TargetFailure::MissingEvidence { .. })
        ) || target.error.is_some() && current.error.is_none()
            || current.error == Some(TargetFailure::RequiredDependencyFailed)
                && target.error.is_some()
                && target.error != Some(TargetFailure::RequiredDependencyFailed)
        {
            *current = target;
        }
    } else {
        results.push(target);
    }
}

pub(super) fn merge_goal(results: &mut Vec<StructureGoalResult>, goal: StructureGoalResult) {
    let current = results.iter_mut().find(|current| {
        current.consumer_id == goal.consumer_id
            && current.goal == goal.goal
            && current.profile_id == goal.profile_id
    });
    match current {
        Some(current) if current.status == domain::structure::TargetStatus::Cancelled => {
            current.work_keys.extend(goal.work_keys);
            current.evidence_ids.extend(goal.evidence_ids);
        }
        Some(current) if current.work_keys.is_empty() => *current = goal,
        Some(current) => {
            current.work_keys.extend(goal.work_keys);
            current.evidence_ids.extend(goal.evidence_ids);
            if goal.error.is_some() && current.error.is_none() {
                current.error = goal.error;
                current.status = goal.status;
            }
            if current.error.is_some()
                && !current.evidence_ids.is_empty()
                && current.status != domain::structure::TargetStatus::Cancelled
            {
                current.status = domain::structure::TargetStatus::Partial;
            }
        }
        None => results.push(goal),
    }
}
