use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use domain::structure::{StructureGoal, StructureGoalFailure};
use import_core::native_processing_service::NativeProcessingProgress;

use super::super::{
    native_processing::{
        register_selected_native_processing, NativeProcessingInput, NativeProcessingSettings,
        NATIVE_PROCESSING_ADAPTER,
    },
    ExecutableRegistry, RuntimeError,
};
use super::{validate_analysis_profiles, AnalysisProfileError};

/// Missing registered producers are named request gaps; malformed profiles fail immediately.
pub fn validate_analysis_registration(
    goals: &BTreeSet<StructureGoal>,
    profiles: &BTreeSet<String>,
    registry: &ExecutableRegistry,
) -> Result<BTreeMap<String, Vec<StructureGoalFailure>>, AnalysisProfileError> {
    let plan = validate_analysis_profiles(goals, profiles)?;
    let mut missing = BTreeMap::<String, Vec<StructureGoalFailure>>::new();
    if !goals.contains(&StructureGoal::Analyze) {
        return Ok(missing);
    }
    if let Some(selection) = plan.native {
        for kind in selection.kinds() {
            let operation = format!("process-{}", kind.as_str());
            if registry
                .get(NATIVE_PROCESSING_ADAPTER, &operation)
                .is_none()
            {
                missing
                    .entry(selection.profile_id().into())
                    .or_default()
                    .push(StructureGoalFailure::MissingProducer {
                        producer_id: format!("{NATIVE_PROCESSING_ADAPTER}/{operation}"),
                    });
            }
        }
    }
    for profile in plan.layers {
        if registry
            .get(profile.id(), "analyze-published-native-state")
            .is_none()
        {
            missing.entry(profile.id().into()).or_default().push(
                StructureGoalFailure::MissingProducer {
                    producer_id: profile.id().into(),
                },
            );
        }
    }
    Ok(missing)
}

pub fn register_requested_analysis(
    registry: &mut ExecutableRegistry,
    goals: &BTreeSet<StructureGoal>,
    profiles: &BTreeSet<String>,
    inputs: Vec<NativeProcessingInput>,
    settings: NativeProcessingSettings,
    read_runtime: analysis_core::analysis_service::AnalysisSourceReadRuntime,
    progress: Option<Arc<dyn NativeProcessingProgress>>,
) -> Result<(), RuntimeError> {
    let plan = validate_analysis_profiles(goals, profiles)?;
    if !goals.contains(&StructureGoal::Analyze) {
        return Ok(());
    }
    if let Some(selection) = plan.native {
        register_selected_native_processing(
            registry,
            inputs,
            settings,
            selection,
            read_runtime,
            progress,
        )?;
    }
    super::super::analysis::register_selected_layer_analysis(registry, &plan.layers)?;
    if !plan.layers.is_empty() {
        super::input_adapter::register(registry)?;
    }
    Ok(())
}
