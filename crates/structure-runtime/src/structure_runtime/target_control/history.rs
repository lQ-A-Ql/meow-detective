use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{ActivityState, RunOwner, RunState, TargetResult, TargetStatus};
use persistence_sqlite::repositories::structure_run_repo::{
    RunActivity, RunPageRequest, StructureRunRepo,
};
use rusqlite::Connection;

use super::{
    super::{frontier::CapabilityEntry, ActivityDefinition, RuntimeError},
    TargetConsumers, TargetControlError,
};

pub(super) struct RetryHistory {
    pub(super) selected: BTreeSet<String>,
    pub(super) definitions: BTreeMap<String, ActivityDefinition>,
    pub(super) capabilities: BTreeMap<String, Vec<CapabilityEntry>>,
    pub(super) sources: BTreeMap<String, BTreeSet<String>>,
    pub(super) attempt_state: RunState,
    pub(super) targets: BTreeMap<String, TargetResult>,
    pub(super) activities: BTreeMap<String, ActivityState>,
    pub(super) unavailable: BTreeSet<String>,
    pub(super) incomplete: BTreeSet<String>,
    pub(super) goal_results: Vec<domain::structure::StructureGoalResult>,
}

impl RetryHistory {
    pub(super) fn load(
        connection: &Connection,
        owner: &RunOwner,
        limit: usize,
        consumers: &mut TargetConsumers,
    ) -> Result<Self, RuntimeError> {
        let repository = StructureRunRepo::new(connection);
        let attempt = repository
            .get_attempt(&owner.key, &owner.attempt_id)?
            .ok_or(RuntimeError::LostOwner)?;
        if attempt.owner != *owner || !attempt.state.allows_retry() {
            return Err(RuntimeError::InvalidDefinition);
        }
        let targets = target_results(&repository, owner)?;
        let mut history = Self {
            selected: targets
                .values()
                .filter(|result| result.status != TargetStatus::Verified)
                .map(|result| result.target_id.clone())
                .collect(),
            definitions: BTreeMap::new(),
            capabilities: BTreeMap::new(),
            sources: BTreeMap::new(),
            attempt_state: attempt.state,
            targets,
            activities: BTreeMap::new(),
            unavailable: BTreeSet::new(),
            incomplete: BTreeSet::new(),
            goal_results: repository.goal_results(&owner.key, &owner.attempt_id)?,
        };
        let mut cursor = None;
        let mut count = 0usize;
        let mut content_count = 0usize;
        loop {
            let page = repository.list_activities(
                &owner.key,
                &owner.attempt_id,
                RunPageRequest {
                    cursor,
                    ..Default::default()
                },
            )?;
            for entry in page.entries {
                count += 1;
                if count > limit + 4096 {
                    return Err(RuntimeError::Capacity);
                }
                content_count += usize::from(entry.registration.definition.get("kind").is_none());
                if content_count > limit {
                    return Err(RuntimeError::Capacity);
                }
                index_activity(
                    connection,
                    &repository,
                    owner,
                    entry,
                    consumers,
                    &mut history,
                )?;
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                break;
            }
        }
        if content_count == 0
            && matches!(
                attempt.state,
                RunState::Cancelled | RunState::Interrupted | RunState::Failed
            )
        {
            history.selected.extend(consumers.requested.iter().cloned());
        }
        if history.selected.len() > 4096 {
            return Err(TargetControlError::Capacity.into());
        }
        Ok(history)
    }
}

fn target_results(
    repository: &StructureRunRepo<'_>,
    owner: &RunOwner,
) -> Result<BTreeMap<String, TargetResult>, RuntimeError> {
    let mut selected = BTreeMap::new();
    let mut cursor = None;
    loop {
        let page = repository.list_targets(
            &owner.key,
            &owner.attempt_id,
            RunPageRequest {
                cursor,
                ..Default::default()
            },
        )?;
        for result in page.entries {
            selected.insert(result.target_id.clone(), result);
        }
        if selected.len() > 4096 {
            return Err(RuntimeError::Capacity);
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            break;
        }
    }
    Ok(selected)
}

fn index_activity(
    connection: &Connection,
    repository: &StructureRunRepo<'_>,
    owner: &RunOwner,
    entry: RunActivity,
    consumers: &mut TargetConsumers,
    history: &mut RetryHistory,
) -> Result<(), RuntimeError> {
    let bootstrap = entry.registration.definition.get("kind").is_some();
    if !bootstrap {
        let definition: super::super::ActivityDefinition =
            serde_json::from_value(entry.registration.definition)
                .map_err(|_| RuntimeError::InvalidDefinition)?;
        consumers.admit_history(&definition)?;
        if let Some(capture) = definition.subject.source() {
            history
                .sources
                .entry(entry.registration.activity.work_key.clone())
                .or_default()
                .insert(capture.source.source_id.clone());
        }
        history
            .definitions
            .insert(entry.registration.activity.work_key.clone(), definition);
    }
    let activity = entry.registration.activity;
    if !bootstrap {
        history
            .activities
            .insert(activity.work_key.clone(), activity.state);
    }
    let output_metadata = activity
        .output_receipt
        .as_ref()
        .map(|receipt| {
            repository.get_checkpoint(&owner.key, &owner.attempt_id, &activity.work_key, receipt)
        })
        .transpose()?
        .flatten();
    if let Some(capabilities) = output_metadata
        .as_ref()
        .and_then(|value| value.payload.get("capabilities"))
    {
        history.capabilities.insert(
            activity.work_key.clone(),
            serde_json::from_value(capabilities.clone())
                .map_err(|_| RuntimeError::InvalidOutput)?,
        );
    }
    if !bootstrap {
        record_receipt_sources(connection, owner, &activity, history)?;
    }
    let incomplete = output_metadata.as_ref().is_some_and(|checkpoint| {
        activity.output_receipt.as_deref() == Some(checkpoint.checkpoint_id.as_str())
            && ["sourceComplete", "processingComplete"]
                .iter()
                .any(|field| {
                    checkpoint
                        .payload
                        .get(field)
                        .and_then(|value| value.as_bool())
                        == Some(false)
                })
    });
    let unavailable = !bootstrap
        && activity.state == ActivityState::Succeeded
        && repository
            .activity_unavailability(&owner.key, &owner.attempt_id, &activity.work_key)?
            .is_some();
    if incomplete {
        history.incomplete.insert(activity.work_key.clone());
    }
    if unavailable {
        history.unavailable.insert(activity.work_key.clone());
    }
    if matches!(
        activity.state,
        ActivityState::Failed | ActivityState::Blocked | ActivityState::Cancelled
    ) || incomplete
        || unavailable
    {
        history.selected.insert(activity.target_id);
    }
    Ok(())
}

fn record_receipt_sources(
    connection: &Connection,
    owner: &RunOwner,
    activity: &persistence_sqlite::repositories::structure_activity_repo::ActivityRecord,
    history: &mut RetryHistory,
) -> Result<(), RuntimeError> {
    use persistence_sqlite::repositories::structure_receipt_repo::StructureReceiptRepo;
    if let Some(receipt) = activity.output_receipt.as_ref() {
        let receipt = StructureReceiptRepo::new(connection)
            .get_for_run(owner, receipt)?
            .ok_or(RuntimeError::InvalidOutput)?;
        history
            .sources
            .entry(activity.work_key.clone())
            .or_default()
            .extend(
                receipt
                    .dependency_revisions()
                    .iter()
                    .map(|source| source.source_id.clone()),
            );
    }
    Ok(())
}
