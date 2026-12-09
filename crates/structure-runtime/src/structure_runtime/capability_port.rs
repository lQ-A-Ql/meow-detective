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
    pub connection: &'run rusqlite::Connection,
    pub case_root: &'run Path,
    pub owner: &'run domain::structure::RunOwner,
    pub job: &'run domain::JobId,
    pub cancel: &'run Arc<AtomicBool>,
    pub phase: RunTaskPhase,
}

/// The application supplies trusted readers owned by the active case.
pub trait RuntimeCapabilityPort: Send + Sync {
    fn run_task_event(&self, event: RunTaskEvent<'_>) -> std::io::Result<()>;
    fn timeline_policy(&self) -> import_core::native_processing_service::TimelineProjectionPolicy;
    fn analysis_runtime(&self) -> analysis_core::analysis_service::AnalysisSourceReadRuntime;

    fn import_profiler(&self) -> Option<import_core::native_catalog_service::ImportProfiler>;

    fn processing_progress(&self) -> Option<Arc<dyn NativeProcessingProgress>>;

    fn import_events(
        &self,
    ) -> Option<Arc<dyn import_core::native_catalog_service::ImportEventSink + Send>>;

    fn configure(
        &self,
        connection: &rusqlite::Connection,
        request: &StructureRequest,
        registry: &mut ExecutableRegistry,
        seeds: &mut Vec<CapabilityEntry>,
    ) -> Result<(), RuntimeError>;
}
