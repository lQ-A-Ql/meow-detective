use std::sync::Arc;

use domain::structure::StructureRequest;
use import_core::native_processing_service::NativeProcessingProgress;

use super::{frontier::CapabilityEntry, ExecutableRegistry, RuntimeError};

/// The application supplies trusted readers owned by the active case.
pub trait RuntimeCapabilityPort: Send + Sync {
    fn timeline_policy(&self) -> import_core::native_processing_service::TimelineProjectionPolicy;

    fn import_profiler(&self) -> Option<import_core::import_pipeline::ImportProfiler>;

    fn processing_progress(&self) -> Option<Arc<dyn NativeProcessingProgress>>;

    fn import_events(
        &self,
    ) -> Option<Arc<dyn import_core::import_pipeline::ImportEventSink + Send>>;

    fn configure(
        &self,
        connection: &rusqlite::Connection,
        request: &StructureRequest,
        registry: &mut ExecutableRegistry,
        seeds: &mut Vec<CapabilityEntry>,
    ) -> Result<(), RuntimeError>;
}
