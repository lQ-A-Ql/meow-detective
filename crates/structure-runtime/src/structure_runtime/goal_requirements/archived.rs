use crate::runs::NativeProcessingKind;
use domain::structure::{
    ActivityState, StructureGoal, StructureGoalFailure, StructureGoalResult, TargetStatus,
};
use persistence_sqlite::repositories::RunActivity;
use persistence_sqlite::repositories::StructureRunRepo;
use serde::Deserialize;

use super::super::{
    frontier::CapabilityEntry, native_processing::NATIVE_PROCESSING_ADAPTER, RuntimeError,
};
use super::{completion::GoalContext, outputs};

pub(super) fn work<'a>(
    context: &'a GoalContext<'_>,
    consumer: &'a str,
    profile: Option<&'a str>,
) -> impl Iterator<Item = Result<RunActivity, RuntimeError>> + 'a {
    let repository = StructureRunRepo::new(&*context.start.connection);
    let owner = context.start.owner;
    context
        .report
        .goal_results
        .iter()
        .filter(move |goal| {
            goal.consumer_id == consumer
                && goal.goal == StructureGoal::Analyze
                && profile.is_none_or(|profile| goal.profile_id.as_deref() == Some(profile))
        })
        .flat_map(|goal| &goal.work_keys)
        .filter(|key| {
            !context
                .report
                .activities
                .iter()
                .any(|activity| &activity.work_key == *key)
        })
        .map(move |key| {
            repository
                .get_activity(&owner.key, &owner.attempt_id, key)?
                .ok_or(RuntimeError::InvalidOutput)
        })
}

pub(super) fn evaluate(
    context: &GoalContext<'_>,
    result: &mut StructureGoalResult,
    adapter: &str,
    operation: &str,
    kind: Option<NativeProcessingKind>,
) -> Result<bool, RuntimeError> {
    let repository = StructureRunRepo::new(&*context.start.connection);
    let owner = context.start.owner;
    let mut found = false;
    let consumer = result.consumer_id.clone();
    let profile = result.profile_id.clone();
    for stored in work(context, &consumer, profile.as_deref()) {
        let stored = stored?;
        let definition = &stored.registration.definition;
        if definition["work"]["adapterId"] != adapter
            || definition["work"]["operationId"] != operation
        {
            continue;
        }
        found = true;
        let activity = &stored.registration.activity;
        if activity.state != ActivityState::Succeeded {
            outputs::record(activity, None, result)?;
            continue;
        }
        let key = &activity.work_key;
        let failure = repository.activity_unavailability(&owner.key, &owner.attempt_id, key)?;
        outputs::record(activity, failure.as_ref(), result)?;
        if failure.is_some() {
            continue;
        }
        if let Some(kind) = kind {
            let receipt = activity
                .output_receipt
                .as_deref()
                .ok_or(RuntimeError::InvalidOutput)?;
            let checkpoint = repository
                .get_checkpoint(&owner.key, &owner.attempt_id, key, receipt)?
                .ok_or(RuntimeError::InvalidOutput)?;
            if checkpoint.payload["analysisProfile"] != adapter
                || definition["work"]["goalId"] != kind.as_str()
            {
                return Err(RuntimeError::InvalidOutput);
            }
            if !checkpoint.payload["processingComplete"]
                .as_bool()
                .ok_or(RuntimeError::InvalidOutput)?
            {
                outputs::fail(
                    result,
                    StructureGoalFailure::IncompleteOutput,
                    TargetStatus::Partial,
                );
            }
        }
    }
    Ok(found)
}

pub(super) fn namespace(
    context: &GoalContext<'_>,
    consumer: &str,
) -> Result<Option<CapabilityEntry>, RuntimeError> {
    // A retiring stage still carries the same qualified namespace input as its
    // archived definition, even after the original catalog capability is evicted.
    for activity in &context.report.activities {
        let definition = context
            .dag
            .get(&activity.work_key)
            .ok_or(RuntimeError::InvalidOutput)?;
        if definition.work.adapter_id != NATIVE_PROCESSING_ADAPTER
            || !super::matching::analysis_consumer(
                context,
                &activity.work_key,
                definition,
                consumer,
            )?
        {
            continue;
        }
        return namespace_entry(&definition.parameters, &definition.scope_id).map(Some);
    }
    for stored in work(context, consumer, None) {
        let stored = stored?;
        let definition = stored.registration.definition;
        if definition["work"]["adapterId"] != NATIVE_PROCESSING_ADAPTER {
            continue;
        }
        let scope = definition["scopeId"]
            .as_str()
            .ok_or(RuntimeError::InvalidOutput)?;
        return namespace_entry(&definition["parameters"], scope).map(Some);
    }
    Ok(None)
}

fn namespace_entry(
    parameters: &serde_json::Value,
    scope: &str,
) -> Result<CapabilityEntry, RuntimeError> {
    Ok(CapabilityEntry {
        capability: Deserialize::deserialize(&parameters["input"])?,
        native_roles: Deserialize::deserialize(&parameters["nativeRoles"])?,
        scope_id: scope.into(),
    })
}
