use std::collections::BTreeMap;

use domain::structure::{StructureGoal, StructureGoalResult, TargetFailure, TargetResult};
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
    start: &mut RuntimeStart<'_>,
    key: &str,
    output: &WindowOutput,
    guards: Vec<source_kernel::source_runtime::publication_guard::SourcePublicationGuard>,
) -> Result<(), RuntimeError> {
    let payload = serde_json::to_value(output)?;
    super::analysis::validate_output_budget(&payload, start.request.resource_policy.page_bytes)?;
    let owner = start.owner;
    let operation = |connection: &mut persistence_sqlite::CaseWriteSession| {
        connection.with_immediate_tx(|transaction| -> Result<(), RuntimeError> {
            let repository = StructureRunRepo::new(transaction);
            repository.record_window_output_in_transaction(owner, key, &payload)?;
            for (key, failure) in &output.unavailable {
                repository.record_activity_unavailability_in_transaction(owner, key, failure)?;
            }
            Ok(())
        })
    };
    if guards.is_empty() {
        operation(start.connection)
    } else {
        source_kernel::source_runtime::lease::SourcePublicationFence::with_case_guards(
            start.connection,
            guards,
            operation,
        )
        .map_err(|error| match error {
            RuntimeError::Io(error) => super::proof_state::classify(error),
            error => error,
        })
    }
}

pub(super) fn restore(
    start: &RuntimeStart<'_>,
    capabilities: &super::frontier::CapabilityIndex,
    report: &mut RuntimeReport,
) -> Result<(), RuntimeError> {
    let repository = StructureRunRepo::new(&*start.connection);
    let mut target_indices = BTreeMap::new();
    for (index, target) in report.target_results.iter().enumerate() {
        target_indices
            .entry(target.target_id.clone())
            .or_insert(index);
    }
    let mut goals = GoalResults::from(std::mem::take(&mut report.goal_results));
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
                merge_target(&mut report.target_results, &mut target_indices, target);
            }
            for goal in output.goals {
                goals.merge(goal);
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
    report.goal_results = goals.into_vec();
    Ok(())
}

fn merge_target(
    results: &mut Vec<TargetResult>,
    indices: &mut BTreeMap<String, usize>,
    target: TargetResult,
) {
    if let Some(index) = indices.get(&target.target_id) {
        let current = &mut results[*index];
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
        indices.insert(target.target_id.clone(), results.len());
        results.push(target);
    }
}

pub(super) struct GoalResults {
    results: Vec<StructureGoalResult>,
    indices: BTreeMap<(String, StructureGoal, Option<String>), usize>,
}

impl From<Vec<StructureGoalResult>> for GoalResults {
    fn from(results: Vec<StructureGoalResult>) -> Self {
        let mut indices = BTreeMap::new();
        for (index, goal) in results.iter().enumerate() {
            indices
                .entry((goal.consumer_id.clone(), goal.goal, goal.profile_id.clone()))
                .or_insert(index);
        }
        Self { results, indices }
    }
}

impl GoalResults {
    pub fn into_vec(self) -> Vec<StructureGoalResult> {
        self.results
    }

    pub fn merge(&mut self, goal: StructureGoalResult) {
        let key = (goal.consumer_id.clone(), goal.goal, goal.profile_id.clone());
        let current = self
            .indices
            .get(&key)
            .map(|index| &mut self.results[*index]);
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
            None => {
                self.indices.insert(key, self.results.len());
                self.results.push(goal);
            }
        }
    }
}
