use domain::{
    structure::{StructureGoal, StructureGoalFailure, StructureGoalResult, TargetStatus},
    DataSourcePlatform,
};
use import_core::native_processing_service::NativeProcessingKind;

use super::super::{
    native_processing::{NativeProcessingSelection, NATIVE_PROCESSING_ADAPTER},
    RuntimeError,
};
use super::producer::evaluate as producer;
use super::{
    completion::{cancelled, GoalContext},
    matching, outputs, validate_analysis_profiles,
};

pub(super) fn evaluate(
    context: &GoalContext<'_>,
    consumer: &str,
    profile: &str,
) -> Result<StructureGoalResult, RuntimeError> {
    let mut result = outputs::empty(consumer, StructureGoal::Analyze, Some(profile));
    if cancelled(context, &mut result) {
        return outputs::finish(result);
    }
    if profile == "native-import" && metadata_only(context, consumer, &mut result)? {
        return outputs::finish(result);
    }
    let plan =
        validate_analysis_profiles(&context.request.goals, &context.request.analysis_profiles)?;
    if let Some(selection) = plan
        .native
        .filter(|selection| selection.profile_id() == profile)
    {
        match matching::namespace_scope(context, consumer) {
            Some(false) => {
                outputs::fail(
                    &mut result,
                    StructureGoalFailure::UnsupportedScope,
                    TargetStatus::UnsupportedFeature,
                );
                return outputs::finish(result);
            }
            None if !context.request.targets.is_empty() => {
                outputs::fail(
                    &mut result,
                    matching::missing_namespace(),
                    TargetStatus::NeedsEvidence,
                );
                return outputs::finish(result);
            }
            _ => {}
        }
        let Some(platform) = matching::platform(context, consumer)? else {
            outputs::fail(
                &mut result,
                matching::missing_namespace(),
                TargetStatus::NeedsEvidence,
            );
            return outputs::finish(result);
        };
        if selection == NativeProcessingSelection::Artifacts
            && platform == DataSourcePlatform::Unknown
        {
            outputs::fail(
                &mut result,
                StructureGoalFailure::UnsupportedPlatform {
                    platform: platform.as_storage_str().into(),
                },
                TargetStatus::UnsupportedFeature,
            );
            return outputs::finish(result);
        }
        for kind in required_kinds(selection, platform) {
            producer(
                context,
                &mut result,
                NATIVE_PROCESSING_ADAPTER,
                &format!("process-{}", kind.as_str()),
                Some(kind),
            )?;
        }
    } else {
        if profile == "guest-linux-artifacts" {
            if let Some(platform) = matching::platform(context, consumer)? {
                if platform != DataSourcePlatform::Linux {
                    outputs::fail(
                        &mut result,
                        StructureGoalFailure::UnsupportedPlatform {
                            platform: platform.as_storage_str().into(),
                        },
                        TargetStatus::UnsupportedFeature,
                    );
                    return outputs::finish(result);
                }
            }
        }
        producer(
            context,
            &mut result,
            profile,
            "analyze-published-native-state",
            None,
        )?;
    }
    outputs::finish(result)
}

fn metadata_only(
    context: &GoalContext<'_>,
    consumer: &str,
    result: &mut StructureGoalResult,
) -> Result<bool, RuntimeError> {
    let layers = super::default_metadata::applicable(context, consumer)?;
    for layer in &layers {
        producer(
            context,
            result,
            layer.id(),
            "analyze-published-native-state",
            None,
        )?;
    }
    Ok(!layers.is_empty() && !super::default_metadata::has_namespace(context, consumer)?)
}

fn required_kinds(
    selection: NativeProcessingSelection,
    platform: DataSourcePlatform,
) -> Vec<NativeProcessingKind> {
    let guest = match platform {
        DataSourcePlatform::Windows | DataSourcePlatform::Linux => {
            Some(NativeProcessingKind::Artifacts)
        }
        DataSourcePlatform::Android => Some(NativeProcessingKind::Android),
        DataSourcePlatform::Unknown => None,
    };
    match selection {
        NativeProcessingSelection::All => [
            Some(NativeProcessingKind::Graph),
            Some(NativeProcessingKind::Platform),
            Some(NativeProcessingKind::Search),
            Some(NativeProcessingKind::Timeline),
            guest,
        ]
        .into_iter()
        .flatten()
        .collect(),
        NativeProcessingSelection::Artifacts => guest.into_iter().collect(),
        NativeProcessingSelection::Timeline => vec![NativeProcessingKind::Timeline],
    }
}
