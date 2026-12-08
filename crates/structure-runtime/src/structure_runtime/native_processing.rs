mod binding;
mod control;
mod definition;
mod execute;
mod output;
mod selection;
mod settings;

use std::{collections::BTreeMap, sync::Arc};

use analysis_core::analysis_service::AnalysisSourceReadRuntime;
use domain::{structure::SourceCaptureRef, DataSourcePlatform};
use import_core::import_analysis::ImportAnalysisMode;
use import_core::native_processing_service::NativeProcessingProgress;

use super::{ExecutableRegistry, RuntimeError};

pub const NATIVE_PROCESSING_ADAPTER: &str = "native-processing";
pub const NATIVE_PROCESSING_VERSION: &str = "native-processing/1";
pub use selection::NativeProcessingSelection;
pub use settings::ProcessingSettings as NativeProcessingSettings;

#[derive(Clone)]
pub struct NativeProcessingInput {
    pub capture: SourceCaptureRef,
    pub platform: DataSourcePlatform,
    pub analysis_mode: ImportAnalysisMode,
    pub max_workers: Option<usize>,
}

pub fn register_selected_native_processing(
    registry: &mut ExecutableRegistry,
    inputs: Vec<NativeProcessingInput>,
    settings: NativeProcessingSettings,
    selection: NativeProcessingSelection,
    read_runtime: AnalysisSourceReadRuntime,
    progress: Option<Arc<dyn NativeProcessingProgress>>,
) -> Result<(), RuntimeError> {
    if settings.max_workers == Some(0) {
        return Err(RuntimeError::InvalidRegistration);
    }
    if selection
        .kinds()
        .contains(&import_core::native_processing_service::NativeProcessingKind::Timeline)
        && settings.projection_policy.validate().is_err()
    {
        return Err(RuntimeError::InvalidRegistration);
    }
    let mut input_settings = BTreeMap::new();
    for input in inputs {
        input
            .capture
            .validate()
            .map_err(|_| RuntimeError::InvalidRegistration)?;
        if input.max_workers == Some(0)
            || input_settings
                .insert(input.capture.source.source_id.clone(), input)
                .is_some()
        {
            return Err(RuntimeError::InvalidRegistration);
        }
    }
    let inputs = std::sync::Arc::new(input_settings);
    for &kind in selection.kinds() {
        registry.register(Box::new(binding::ProcessingOperation {
            kind,
            selection,
            inputs: inputs.clone(),
            analysis_mode: settings.analysis_mode,
            max_workers: settings.max_workers,
            projection_policy: settings.projection_policy,
            read_runtime: read_runtime.clone(),
            progress: progress.clone(),
        }))?;
    }
    Ok(())
}
