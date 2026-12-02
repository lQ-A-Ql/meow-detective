//! Trusted runtime-only reader access configured by the application owner.

use std::sync::Arc;

use domain::structure::StructureRequest;
use evidence_access::{
    bitlocker_runtime::BitLockerUnlockRegistry, file_service::PreviewRuntimeRegistry,
};
use structure_runtime::structure_runtime::{
    frontier::CapabilityEntry, ExecutableRegistry, RuntimeCapabilityPort, RuntimeError,
};

use crate::bitlocker_service::catalog::BitLockerReaderPort;

pub use import_core::native_processing_service::NativeProcessingProgress;
use import_core::native_processing_service::TimelineProjectionPolicy;

#[derive(Clone)]
pub struct StructureRunCapabilityPort {
    bitlocker: BitLockerReaderPort,
    processing_progress:
        Option<Arc<dyn import_core::native_processing_service::NativeProcessingProgress>>,
    import_events: Option<Arc<dyn import_core::import_pipeline::ImportEventSink + Send>>,
    import_profiler: Option<import_core::import_pipeline::ImportProfiler>,
    timeline_policy: TimelineProjectionPolicy,
}

impl StructureRunCapabilityPort {
    pub fn ordinary() -> Self {
        Self {
            bitlocker: BitLockerReaderPort::Unavailable,
            processing_progress: None,
            import_events: None,
            import_profiler: None,
            timeline_policy: TimelineProjectionPolicy::default(),
        }
    }

    pub fn with_bitlocker(
        preview: Arc<PreviewRuntimeRegistry>,
        registry: Arc<BitLockerUnlockRegistry>,
    ) -> Self {
        Self {
            bitlocker: BitLockerReaderPort::Registered { preview, registry },
            processing_progress: None,
            import_events: None,
            import_profiler: None,
            timeline_policy: TimelineProjectionPolicy::default(),
        }
    }

    pub fn with_processing_progress(
        &self,
        progress: Arc<dyn import_core::native_processing_service::NativeProcessingProgress>,
    ) -> Self {
        Self {
            bitlocker: self.bitlocker.clone(),
            processing_progress: Some(progress),
            import_events: self.import_events.clone(),
            import_profiler: self.import_profiler.clone(),
            timeline_policy: self.timeline_policy,
        }
    }

    pub fn with_import_events(
        &self,
        events: Arc<dyn import_core::import_pipeline::ImportEventSink + Send>,
    ) -> Self {
        Self {
            bitlocker: self.bitlocker.clone(),
            processing_progress: self.processing_progress.clone(),
            import_events: Some(events),
            import_profiler: self.import_profiler.clone(),
            timeline_policy: self.timeline_policy,
        }
    }

    pub fn with_import_profiler(
        &self,
        profiler: import_core::import_pipeline::ImportProfiler,
    ) -> Self {
        Self {
            bitlocker: self.bitlocker.clone(),
            processing_progress: self.processing_progress.clone(),
            import_events: self.import_events.clone(),
            import_profiler: Some(profiler),
            timeline_policy: self.timeline_policy,
        }
    }

    pub fn with_timeline_policy(&self, policy: TimelineProjectionPolicy) -> Self {
        Self {
            bitlocker: self.bitlocker.clone(),
            processing_progress: self.processing_progress.clone(),
            import_events: self.import_events.clone(),
            import_profiler: self.import_profiler.clone(),
            timeline_policy: policy,
        }
    }
}

impl RuntimeCapabilityPort for StructureRunCapabilityPort {
    fn timeline_policy(&self) -> TimelineProjectionPolicy {
        self.timeline_policy
    }

    fn import_profiler(&self) -> Option<import_core::import_pipeline::ImportProfiler> {
        self.import_profiler.clone()
    }

    fn import_events(
        &self,
    ) -> Option<Arc<dyn import_core::import_pipeline::ImportEventSink + Send>> {
        self.import_events.clone()
    }
    fn processing_progress(
        &self,
    ) -> Option<Arc<dyn import_core::native_processing_service::NativeProcessingProgress>> {
        self.processing_progress.clone()
    }

    fn configure(
        &self,
        connection: &rusqlite::Connection,
        request: &StructureRequest,
        registry: &mut ExecutableRegistry,
        seeds: &mut Vec<CapabilityEntry>,
    ) -> Result<(), RuntimeError> {
        crate::bitlocker_service::catalog::configure(
            &self.bitlocker,
            connection,
            request,
            registry,
            seeds,
        )
    }
}
