use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::StructureRequest;
use import_core::native_processing_service::NativeProcessingProgress;

use super::{frontier::CapabilityEntry, ExecutableRegistry, RuntimeError};

pub enum RunTaskPhase {
    Queued,
    Started,
    Finished(domain::structure::RunState),
}

pub struct RunTaskEvent<'run> {
    pub connection: persistence_sqlite::CaseReadView<'run>,
    pub case_root: &'run Path,
    pub owner: &'run domain::structure::RunOwner,
    pub job: &'run domain::JobId,
    pub cancel: &'run Arc<AtomicBool>,
    pub phase: RunTaskPhase,
}

/// Lifecycle notifications emitted when structure-run jobs queue, start, or finish.
pub trait RunLifecyclePort: Send + Sync {
    fn run_task_event(&self, event: RunTaskEvent<'_>) -> std::io::Result<()>;
}

/// Optional telemetry, profiler, and progress sinks injected into import and processing phases.
pub trait RunTelemetryPort: Send + Sync {
    fn import_profiler(&self) -> Option<import_core::native_catalog_service::ImportProfiler>;

    fn processing_progress(&self) -> Option<Arc<dyn NativeProcessingProgress>>;

    fn import_events(
        &self,
    ) -> Option<Arc<dyn import_core::native_catalog_service::ImportEventSink + Send>>;
}

/// Execution-policy and read-runtime configuration for analysis and timeline phases.
pub trait AnalysisExecutionPort: Send + Sync {
    fn timeline_policy(&self) -> import_core::native_processing_service::TimelineProjectionPolicy;

    fn analysis_runtime(&self) -> analysis_core::analysis_service::AnalysisSourceReadRuntime;
}

/// Trusted volume/reader seed registration (for example, unlocked BitLocker volumes).
pub trait VolumeRegistrationPort: Send + Sync {
    fn configure(
        &self,
        connection: persistence_sqlite::CaseReadView<'_>,
        request: &StructureRequest,
        registry: &mut ExecutableRegistry,
        seeds: &mut Vec<CapabilityEntry>,
    ) -> Result<(), RuntimeError>;
}

/// Composite runtime capability port satisfied by any application owner implementing the
/// four segregated sub-ports.
pub trait RuntimeCapabilityPort:
    RunLifecyclePort + RunTelemetryPort + AnalysisExecutionPort + VolumeRegistrationPort
{
}

impl<T> RuntimeCapabilityPort for T where
    T: RunLifecyclePort + RunTelemetryPort + AnalysisExecutionPort + VolumeRegistrationPort
{
}
