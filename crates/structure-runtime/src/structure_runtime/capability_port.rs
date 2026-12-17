use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::StructureRequest;
use import_core::processing::NativeProcessingProgress;
use persistence_sqlite::{CaseReadAccess, CaseWriteSession};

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

/// The terminal notification borrows the same case writer that settled the run.
pub struct RunTaskCompletion<'run> {
    pub case_root: &'run Path,
    pub owner: &'run domain::structure::RunOwner,
    pub job: &'run domain::JobId,
    pub cancel: &'run Arc<AtomicBool>,
    pub state: domain::structure::RunState,
}

impl<'run> RunTaskCompletion<'run> {
    pub fn notification(
        self,
        connection: persistence_sqlite::CaseReadView<'run>,
    ) -> RunTaskEvent<'run> {
        RunTaskEvent {
            connection,
            case_root: self.case_root,
            owner: self.owner,
            job: self.job,
            cancel: self.cancel,
            phase: RunTaskPhase::Finished(self.state),
        }
    }
}

/// Lifecycle notifications emitted when structure-run jobs queue, start, or finish.
pub trait RunLifecyclePort: Send + Sync {
    fn run_task_event(&self, event: RunTaskEvent<'_>) -> std::io::Result<()>;

    /// Application-owned finalizers may persist terminal state before notifying observers.
    fn finish_run_task(
        &self,
        connection: &mut CaseWriteSession,
        completion: RunTaskCompletion<'_>,
    ) -> std::io::Result<()> {
        self.run_task_event(completion.notification(connection.read()))
    }
}

/// Optional telemetry, profiler, and progress sinks injected into import and processing phases.
pub trait RunTelemetryPort: Send + Sync {
    fn import_profiler(&self) -> Option<import_core::catalog::ImportProfiler>;

    fn processing_progress(&self) -> Option<Arc<dyn NativeProcessingProgress>>;

    fn import_events(&self) -> Option<Arc<dyn import_core::catalog::ImportEventSink + Send>>;
}

/// Execution-policy and read-runtime configuration for analysis and timeline phases.
pub trait AnalysisExecutionPort: Send + Sync {
    fn timeline_policy(&self) -> import_core::processing::TimelineProjectionPolicy;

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
