use std::collections::BTreeSet;

use domain::structure::{ActivityState, RunOwner, RunState, StructureResourcePolicy, TargetStatus};
use persistence_sqlite::repositories::structure_run_repo::{RunPageRequest, StructureRunRepo};
use rusqlite::Connection;

use super::{super::RuntimeError, TargetConsumers};

pub(super) fn retry_candidates(
    connection: &Connection,
    owner: &RunOwner,
    consumers: &TargetConsumers,
    policy: &StructureResourcePolicy,
) -> Result<BTreeSet<String>, RuntimeError> {
    let repository = StructureRunRepo::new(connection);
    let attempt = repository
        .get_attempt(&owner.key, &owner.attempt_id)?
        .ok_or(RuntimeError::LostOwner)?;
    if attempt.owner != *owner || !attempt.state.allows_retry() {
        return Err(RuntimeError::InvalidDefinition);
    }
    let budget = RunPageRequest {
        limit: policy.page_rows.min(policy.active_work_items).min(512) as u16,
        max_bytes: policy.page_bytes.min(4 * 1024 * 1024) as u32,
        cursor: None,
    };
    let mut selected = BTreeSet::new();
    let mut cursor = None;
    loop {
        let page = repository.list_targets(
            &owner.key,
            &owner.attempt_id,
            RunPageRequest {
                cursor,
                ..budget.clone()
            },
        )?;
        selected.extend(
            page.entries
                .into_iter()
                .filter(|target| target.status != TargetStatus::Verified)
                .map(|target| target.target_id),
        );
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    for goal in repository.goal_results(&owner.key, &owner.attempt_id)? {
        if goal.status != TargetStatus::Verified {
            if goal.consumer_id == consumers.request_id {
                selected.extend(consumers.requested.iter().cloned());
            } else {
                selected.insert(goal.consumer_id);
            }
        }
    }
    let mut content = false;
    let mut cursor = None;
    loop {
        let page = repository.list_activities(
            &owner.key,
            &owner.attempt_id,
            RunPageRequest {
                cursor,
                ..budget.clone()
            },
        )?;
        for entry in page.entries {
            if entry.registration.definition.get("kind").is_some() {
                continue;
            }
            content = true;
            let activity = entry.registration.activity;
            if requires_retry(&repository, owner, &activity)? {
                selected.insert(activity.target_id);
            }
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    if (!content
        && matches!(
            attempt.state,
            RunState::Cancelled | RunState::Interrupted | RunState::Failed
        ))
        || (attempt.state == RunState::Interrupted && selected.is_empty())
    {
        selected.extend(consumers.requested.iter().cloned());
    }
    Ok(selected)
}

fn requires_retry(
    repository: &StructureRunRepo<'_>,
    owner: &RunOwner,
    activity: &persistence_sqlite::repositories::structure_activity_repo::ActivityRecord,
) -> Result<bool, RuntimeError> {
    if activity.state != ActivityState::Succeeded
        || repository
            .activity_unavailability(&owner.key, &owner.attempt_id, &activity.work_key)?
            .is_some()
        || repository.activity_lineage_pending(owner, &activity.work_key)?
    {
        return Ok(true);
    }
    let receipt = activity
        .output_receipt
        .as_ref()
        .ok_or(RuntimeError::InvalidOutput)?;
    let checkpoint = repository
        .get_checkpoint(&owner.key, &owner.attempt_id, &activity.work_key, receipt)?
        .ok_or(RuntimeError::InvalidOutput)?;
    Ok(["sourceComplete", "processingComplete"]
        .iter()
        .any(|field| checkpoint.payload[field].as_bool() == Some(false)))
}
