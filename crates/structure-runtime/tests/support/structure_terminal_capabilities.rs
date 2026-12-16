use std::sync::Arc;

use structure_runtime::{
    AnalysisExecutionPort, CapabilityEntry, ExecutableRegistry, RunLifecyclePort, RunTaskEvent,
    RunTelemetryPort, RuntimeError, VolumeRegistrationPort,
};

pub struct Capabilities;

impl RunLifecyclePort for Capabilities {
    fn run_task_event(&self, _: RunTaskEvent<'_>) -> std::io::Result<()> {
        Ok(())
    }
}

impl RunTelemetryPort for Capabilities {
    fn import_profiler(&self) -> Option<import_core::catalog::ImportProfiler> {
        None
    }

    fn processing_progress(
        &self,
    ) -> Option<Arc<dyn import_core::processing::NativeProcessingProgress>> {
        None
    }

    fn import_events(&self) -> Option<Arc<dyn import_core::catalog::ImportEventSink + Send>> {
        None
    }
}

impl AnalysisExecutionPort for Capabilities {
    fn timeline_policy(&self) -> import_core::processing::TimelineProjectionPolicy {
        Default::default()
    }

    fn analysis_runtime(&self) -> analysis_core::analysis_service::AnalysisSourceReadRuntime {
        Default::default()
    }
}

impl VolumeRegistrationPort for Capabilities {
    fn configure(
        &self,
        _: persistence_sqlite::CaseReadView<'_>,
        _: &domain::structure::StructureRequest,
        _: &mut ExecutableRegistry,
        _: &mut Vec<CapabilityEntry>,
    ) -> Result<(), RuntimeError> {
        Ok(())
    }
}
