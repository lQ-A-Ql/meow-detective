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
    matching, outputs,
};

pub(super) fn evaluate(
    context: &GoalContext<'_>,
    consumer: &str,
    profile: &str,
) -> Result<StructureGoalResult, RuntimeError> {
    let mut result = outputs::empty(consumer, StructureGoal::Analyze, Some(profile));
    if cancelled(context, &mut result) {
        return finish(context, result, profile);
    }
    if profile == "native-import" && metadata_only(context, consumer, &mut result)? {
        return finish(context, result, profile);
    }
    if let Some(selection) = context
        .profiles
        .native
        .filter(|selection| selection.profile_id() == profile)
    {
        match matching::namespace_scope(context, consumer)? {
            Some(false) => {
                outputs::fail(
                    &mut result,
                    StructureGoalFailure::UnsupportedScope,
                    TargetStatus::UnsupportedFeature,
                );
                return finish(context, result, profile);
            }
            None if !context.request.targets.is_empty() => {
                outputs::fail(
                    &mut result,
                    matching::missing_namespace(),
                    TargetStatus::NeedsEvidence,
                );
                return finish(context, result, profile);
            }
            _ => {}
        }
        let Some(platform) = matching::platform(context, consumer)? else {
            outputs::fail(
                &mut result,
                matching::missing_namespace(),
                TargetStatus::NeedsEvidence,
            );
            return finish(context, result, profile);
        };
        if (selection == NativeProcessingSelection::Artifacts
            && platform == DataSourcePlatform::Unknown)
            || (selection == NativeProcessingSelection::Plugins
                && !matches!(
                    platform,
                    DataSourcePlatform::Windows | DataSourcePlatform::Linux
                ))
        {
            outputs::fail(
                &mut result,
                StructureGoalFailure::UnsupportedPlatform {
                    platform: platform.as_storage_str().into(),
                },
                TargetStatus::UnsupportedFeature,
            );
            return finish(context, result, profile);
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
                    return finish(context, result, profile);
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
    finish(context, result, profile)
}

fn finish(
    context: &GoalContext<'_>,
    mut result: StructureGoalResult,
    profile: &str,
) -> Result<StructureGoalResult, RuntimeError> {
    if result.work_keys.is_empty() && result.error.is_none() {
        outputs::fail(
            &mut result,
            matching::missing_profile(&context.profiles, profile)?,
            TargetStatus::NeedsEvidence,
        );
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
        NativeProcessingSelection::Plugins => vec![NativeProcessingKind::Plugins],
        NativeProcessingSelection::Search => vec![NativeProcessingKind::Search],
        NativeProcessingSelection::Timeline => vec![NativeProcessingKind::Timeline],
    }
}
