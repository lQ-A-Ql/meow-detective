use std::collections::BTreeSet;
use std::sync::Arc;

use crate::runs::NativeProcessingProgress;
use domain::structure::StructureGoal;

use super::super::{
    native_processing::{
        register_selected_native_processing, NativeProcessingInput, NativeProcessingSettings,
    },
    ExecutableRegistry, RuntimeError,
};
use super::validate_analysis_profiles;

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
