use std::{
    collections::{BTreeMap, BTreeSet},
    sync::Arc,
};

use domain::{
    structure::{
        CapabilityKind, CapabilityRef, SourceCaptureRef, StructureGoal, StructureStage,
        TargetCoverage, VersionSelection,
    },
    DataSourcePlatform,
};
use import_core::native_processing_service::NativeProcessingKind;
use serde::{Deserialize, Serialize};

use super::super::{
    ActivityDefinition, ActivityOutput, BindingContext, BindingDecision, ExecutableDescriptor,
    ExecutionContext, RuntimeError, StructureOperation,
};
use super::{
    settings::ProcessingSettings, NativeProcessingInput, NativeProcessingSelection,
    NATIVE_PROCESSING_ADAPTER, NATIVE_PROCESSING_VERSION,
};

pub(super) struct ProcessingOperation {
    pub kind: NativeProcessingKind,
    pub selection: NativeProcessingSelection,
    pub inputs: Arc<BTreeMap<String, NativeProcessingInput>>,
    pub analysis_mode: import_core::import_analysis::ImportAnalysisMode,
    pub max_workers: Option<usize>,
    pub projection_policy: import_core::native_processing_service::TimelineProjectionPolicy,
    pub read_runtime: analysis_core::analysis_service::AnalysisSourceReadRuntime,
    pub progress: Option<Arc<dyn import_core::native_processing_service::NativeProcessingProgress>>,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Parameters {
    pub capture: SourceCaptureRef,
    pub input: domain::structure::CapabilityRef,
    pub native_roles: BTreeSet<String>,
    pub settings: ProcessingSettings,
    pub plugin_policy: Option<String>,
}

impl StructureOperation for ProcessingOperation {
    fn descriptor(&self) -> ExecutableDescriptor {
        self.descriptor_for(self.kind)
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
        if !matches_request(context.request, &context.changed.capability.view_id)
            || NativeProcessingSelection::from_profiles(&context.request.analysis_profiles)?
                != Some(self.selection)
        {
            return Ok(BindingDecision::NotMatched);
        }
        let Some(capture) = context.source_capture_for_view(&context.changed.capability.view_id)?
        else {
            return Ok(BindingDecision::NotMatched);
        };
        let settings = self.settings(capture, &context.request.resource_policy)?;
        let platform = self.platform(capture, &context.changed.native_roles)?;
        let search_dependency = if self.kind == NativeProcessingKind::Timeline
            && self.selection == NativeProcessingSelection::All
        {
            let Some(key) = context.capability_producer(&context.changed.capability.id) else {
                return Ok(BindingDecision::Deferred);
            };
            Some(key.into())
        } else {
            None
        };
        if (matches!(
            self.kind,
            NativeProcessingKind::Artifacts | NativeProcessingKind::Plugins
        ) && !matches!(
            platform,
            DataSourcePlatform::Windows | DataSourcePlatform::Linux
        )) || (self.kind == NativeProcessingKind::Android
            && platform != DataSourcePlatform::Android)
        {
            return Ok(BindingDecision::NotMatched);
        }
        let definition = super::definition::build(
            self,
            &context.changed.scope_id,
            Parameters {
                capture: capture.clone(),
                input: context.changed.capability.clone(),
                native_roles: context.changed.native_roles.clone(),
                settings,
                plugin_policy: matches!(
                    self.kind,
                    NativeProcessingKind::Artifacts | NativeProcessingKind::Plugins
                )
                .then(|| self.read_runtime.plugin_policy_identity(platform)),
            },
            search_dependency,
        )?;
        Ok(BindingDecision::Bound(vec![definition]))
    }

    fn execute(
        &self,
        activity: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        super::execute::execute(self, activity, context)
    }

    fn restore(
        &self,
        activity: &ActivityDefinition,
        _output: &ActivityOutput,
        context: &ExecutionContext<'_>,
    ) -> Result<(), RuntimeError> {
        super::definition::parameters(self, activity, context)?;
        Ok(())
    }
}

impl ProcessingOperation {
    pub(super) fn descriptor_for(&self, kind: NativeProcessingKind) -> ExecutableDescriptor {
        ExecutableDescriptor {
            adapter_id: NATIVE_PROCESSING_ADAPTER.into(),
            adapter_version: NATIVE_PROCESSING_VERSION.into(),
            operation_id: format!("process-{}", kind.as_str()),
            stage: StructureStage::InvestigationAnalysis,
            input_kind: CapabilityKind::Namespace,
            input_role: if kind == NativeProcessingKind::Timeline
                && self.selection == NativeProcessingSelection::All
            {
                "native-processing-timeline-input".into()
            } else {
                "native-catalog-namespace".into()
            },
        }
    }
}

pub(super) fn validate_input(
    capture: &SourceCaptureRef,
    input: &CapabilityRef,
) -> Result<(), RuntimeError> {
    input
        .validate()
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    if input.kind != CapabilityKind::Namespace
        || input.revision != capture.source.revision
        || !matches!(&input.coverage, TargetCoverage::Namespace(coverage) if coverage.pages.is_empty())
    {
        return Err(RuntimeError::InvalidDefinition);
    }
    Ok(())
}

pub(super) fn matches_request(
    request: &domain::structure::StructureRequest,
    view_id: &str,
) -> bool {
    if !request.goals.contains(&StructureGoal::Analyze)
        || !request.analysis_profiles.iter().any(|profile| {
            matches!(
                profile.as_str(),
                "native-import"
                    | "native-artifacts"
                    | "native-plugins"
                    | "native-timeline"
                    | "native-search"
            )
        })
    {
        return false;
    }
    match &request.version_selection {
        VersionSelection::Current => true,
        VersionSelection::Exact { view_id: selected } => selected == view_id,
        _ => false,
    }
}
