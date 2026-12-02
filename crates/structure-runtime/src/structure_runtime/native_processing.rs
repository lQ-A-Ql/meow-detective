mod binding;
mod control;
mod definition;
mod execute;
mod output;
mod selection;
mod settings;

use std::{collections::BTreeMap, sync::Arc};

use domain::{structure::SourceCaptureRef, DataSourcePlatform};
use import_core::import_analysis::ImportAnalysisMode;
use import_core::native_processing_service::{NativeProcessingProgress, TimelineProjectionPolicy};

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

pub fn register_native_processing(
    registry: &mut ExecutableRegistry,
    inputs: Vec<NativeProcessingInput>,
    analysis_mode: ImportAnalysisMode,
    max_workers: Option<usize>,
    projection_policy: TimelineProjectionPolicy,
    progress: Option<Arc<dyn NativeProcessingProgress>>,
) -> Result<(), RuntimeError> {
    register_selected_native_processing(
        registry,
        inputs,
        analysis_mode,
        max_workers,
        projection_policy,
        NativeProcessingSelection::All,
        progress,
    )
}

pub fn register_selected_native_processing(
    registry: &mut ExecutableRegistry,
    inputs: Vec<NativeProcessingInput>,
    analysis_mode: ImportAnalysisMode,
    max_workers: Option<usize>,
    projection_policy: TimelineProjectionPolicy,
    selection: NativeProcessingSelection,
    progress: Option<Arc<dyn NativeProcessingProgress>>,
) -> Result<(), RuntimeError> {
    if max_workers == Some(0) {
        return Err(RuntimeError::InvalidRegistration);
    }
    if selection
        .kinds()
        .contains(&import_core::native_processing_service::NativeProcessingKind::Timeline)
        && projection_policy.validate().is_err()
    {
        return Err(RuntimeError::InvalidRegistration);
    }
    let mut settings = BTreeMap::new();
    for input in inputs {
        input
            .capture
            .validate()
            .map_err(|_| RuntimeError::InvalidRegistration)?;
        if input.max_workers == Some(0)
            || settings
                .insert(input.capture.source.source_id.clone(), input)
                .is_some()
        {
            return Err(RuntimeError::InvalidRegistration);
        }
    }
    let settings = std::sync::Arc::new(settings);
    for &kind in selection.kinds() {
        registry.register(Box::new(binding::ProcessingOperation {
            kind,
            selection,
            inputs: settings.clone(),
            analysis_mode,
            max_workers,
            projection_policy,
            progress: progress.clone(),
        }))?;
    }
    Ok(())
}
