use domain::structure::{ActivityState, StructureGoalFailure, StructureGoalResult, TargetStatus};
use import_core::native_processing_service::{NativeProcessingKind, NativeProcessingResult};

use super::super::{
    native_processing::NATIVE_PROCESSING_ADAPTER, ActivityDefinition, RuntimeError,
};
use super::{completion::GoalContext, matching, outputs};

pub(super) fn evaluate(
    context: &GoalContext<'_>,
    result: &mut StructureGoalResult,
    adapter: &str,
    operation: &str,
    kind: Option<NativeProcessingKind>,
) -> Result<(), RuntimeError> {
    if context.registry.get(adapter, operation).is_none()
        || (!context.request.adapter_hints.is_empty()
            && !context.request.adapter_hints.contains(adapter))
    {
        outputs::fail(
            result,
            StructureGoalFailure::MissingProducer {
                producer_id: format!("{adapter}/{operation}"),
            },
            TargetStatus::UnsupportedFeature,
        );
        return Ok(());
    }
    let mut found = super::archived::evaluate(context, result, adapter, operation, kind)?;
    for activity in &context.report.activities {
        let definition = context
            .dag
            .get(&activity.work_key)
            .ok_or(RuntimeError::InvalidOutput)?;
        if definition.work.adapter_id != adapter
            || definition.work.operation_id != operation
            || !matching::analysis_consumer(
                context,
                &activity.work_key,
                definition,
                &result.consumer_id,
            )?
        {
            continue;
        }
        found = true;
        outputs::record(
            activity,
            context
                .report
                .unavailable_activities
                .get(&activity.work_key),
            result,
        )?;
        if !context
            .report
            .unavailable_activities
            .contains_key(&activity.work_key)
            && activity.state == ActivityState::Succeeded
            && !validate_output(context, definition, activity, kind)?
        {
            outputs::fail(
                result,
                StructureGoalFailure::IncompleteOutput,
                TargetStatus::Partial,
            );
        }
    }
    if !found && context.finalizing {
        let missing = if adapter == NATIVE_PROCESSING_ADAPTER {
            matching::missing_namespace()
        } else {
            let profile = context
                .profiles
                .layers
                .iter()
                .find(|profile| profile.id() == adapter)
                .ok_or(RuntimeError::InvalidDefinition)?;
            StructureGoalFailure::Target {
                failure: domain::structure::TargetFailure::MissingCapabilities {
                    capabilities: profile.required_capability_kinds(),
                },
            }
        };
        outputs::fail(result, missing, TargetStatus::NeedsEvidence);
    }
    Ok(())
}

fn validate_output(
    context: &GoalContext<'_>,
    definition: &ActivityDefinition,
    activity: &persistence_sqlite::repositories::structure_activity_repo::ActivityRecord,
    kind: Option<NativeProcessingKind>,
) -> Result<bool, RuntimeError> {
    let analysis = context
        .report
        .analysis_results
        .get(&activity.work_key)
        .ok_or(RuntimeError::InvalidOutput)?;
    if analysis.profile_id != definition.work.adapter_id
        || activity.output_receipt.as_deref() != Some(analysis.receipt.id.as_str())
        || analysis.receipt.input_capability_ids != definition.work.input_capability_versions
        || analysis.receipt.source_revision != analysis.source_revision
        || definition
            .subject
            .source()
            .is_some_and(|capture| capture.source != analysis.source_revision)
    {
        return Err(RuntimeError::InvalidOutput);
    }
    let Some(kind) = kind else {
        return Ok(true);
    };
    let output: NativeProcessingResult = serde_json::from_value(analysis.details.clone())?;
    if output.kind != kind
        || output.source_revision != analysis.source_revision
        || definition.work.goal_id != kind.as_str()
    {
        return Err(RuntimeError::InvalidOutput);
    }
    Ok(output.is_complete())
}
