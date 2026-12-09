//! Trusted runtime-only reader access configured by the application owner.

use std::sync::Arc;

use domain::structure::StructureRequest;
use evidence_access::{
    bitlocker_runtime::BitLockerUnlockRegistry, file_service::PreviewRuntimeRegistry,
};
use import_core::application_events::{
    publish_application_event, ApplicationEvent, ApplicationEventSink, JobChange,
};
use structure_runtime::structure_runtime::{
    CapabilityEntry, ExecutableRegistry, RunTaskEvent, RunTaskPhase, RuntimeCapabilityPort,
    RuntimeError,
};

use crate::bitlocker_service::catalog::BitLockerReaderPort;

pub use import_core::native_processing_service::NativeProcessingProgress;
use import_core::native_processing_service::TimelineProjectionPolicy;

#[derive(Clone)]
pub struct StructureRunCapabilityPort {
    bitlocker: BitLockerReaderPort,
    analysis_plugins: Option<analysis_plugins::plugin_loader::PluginLoadReport>,
    processing_progress:
        Option<Arc<dyn import_core::native_processing_service::NativeProcessingProgress>>,
    import_events: Option<Arc<dyn import_core::native_catalog_service::ImportEventSink + Send>>,
    import_profiler: Option<import_core::native_catalog_service::ImportProfiler>,
    application_events: Option<Arc<dyn ApplicationEventSink>>,
    processing_run: Option<Arc<crate::post_import_service::ProcessingRunLifecycle>>,
    timeline_policy: TimelineProjectionPolicy,
}

impl StructureRunCapabilityPort {
    pub fn ordinary() -> Self {
        Self {
            bitlocker: BitLockerReaderPort::Unavailable,
            analysis_plugins: None,
            processing_progress: None,
            import_events: None,
            import_profiler: None,
            application_events: None,
            processing_run: None,
            timeline_policy: TimelineProjectionPolicy::default(),
        }
    }

    pub fn with_bitlocker(
        preview: Arc<PreviewRuntimeRegistry>,
        registry: Arc<BitLockerUnlockRegistry>,
    ) -> Self {
        Self {
            bitlocker: BitLockerReaderPort::Registered { preview, registry },
            analysis_plugins: None,
            processing_progress: None,
            import_events: None,
            import_profiler: None,
            application_events: None,
            processing_run: None,
            timeline_policy: TimelineProjectionPolicy::default(),
        }
    }

    pub fn with_processing_progress(
        &self,
        progress: Arc<dyn import_core::native_processing_service::NativeProcessingProgress>,
    ) -> Self {
        Self {
            bitlocker: self.bitlocker.clone(),
            analysis_plugins: self.analysis_plugins.clone(),
            processing_progress: Some(progress),
            import_events: self.import_events.clone(),
            import_profiler: self.import_profiler.clone(),
            application_events: self.application_events.clone(),
            processing_run: self.processing_run.clone(),
            timeline_policy: self.timeline_policy,
        }
    }

    pub fn with_import_events(
        &self,
        events: Arc<dyn import_core::native_catalog_service::ImportEventSink + Send>,
    ) -> Self {
        Self {
            bitlocker: self.bitlocker.clone(),
            analysis_plugins: self.analysis_plugins.clone(),
            processing_progress: self.processing_progress.clone(),
            import_events: Some(events),
            import_profiler: self.import_profiler.clone(),
            application_events: self.application_events.clone(),
            processing_run: self.processing_run.clone(),
            timeline_policy: self.timeline_policy,
        }
    }

    pub fn with_import_profiler(
        &self,
        profiler: import_core::native_catalog_service::ImportProfiler,
    ) -> Self {
        Self {
            bitlocker: self.bitlocker.clone(),
            analysis_plugins: self.analysis_plugins.clone(),
            processing_progress: self.processing_progress.clone(),
            import_events: self.import_events.clone(),
            import_profiler: Some(profiler),
            application_events: self.application_events.clone(),
            processing_run: self.processing_run.clone(),
            timeline_policy: self.timeline_policy,
        }
    }

    pub fn with_timeline_policy(&self, policy: TimelineProjectionPolicy) -> Self {
        Self {
            bitlocker: self.bitlocker.clone(),
            analysis_plugins: self.analysis_plugins.clone(),
            processing_progress: self.processing_progress.clone(),
            import_events: self.import_events.clone(),
            import_profiler: self.import_profiler.clone(),
            application_events: self.application_events.clone(),
            processing_run: self.processing_run.clone(),
            timeline_policy: policy,
        }
    }

    pub fn with_application_events(&self, events: Arc<dyn ApplicationEventSink>) -> Self {
        Self {
            bitlocker: self.bitlocker.clone(),
            analysis_plugins: self.analysis_plugins.clone(),
            processing_progress: self.processing_progress.clone(),
            import_events: self.import_events.clone(),
            import_profiler: self.import_profiler.clone(),
            application_events: Some(events),
            processing_run: self.processing_run.clone(),
            timeline_policy: self.timeline_policy,
        }
    }

    pub(crate) fn with_processing_run(
        &self,
        processing: Arc<crate::post_import_service::ProcessingRunLifecycle>,
    ) -> Self {
        let mut configured = self.clone();
        configured.processing_run = Some(processing);
        configured
    }

    pub fn with_plugins(&self, plugins: analysis_plugins::plugin_loader::PluginLoadReport) -> Self {
        let mut configured = self.clone();
        configured.analysis_plugins = Some(plugins);
        configured
    }
}

impl RuntimeCapabilityPort for StructureRunCapabilityPort {
    fn run_task_event(&self, event: RunTaskEvent<'_>) -> std::io::Result<()> {
        if let Some(processing) = &self.processing_run {
            return processing.notify(event);
        }
        let Some(events) = &self.application_events else {
            return Ok(());
        };
        let job = persistence_sqlite::repositories::job_repo::JobRepo::new(event.connection)
            .find_by_id(event.job)
            .map_err(std::io::Error::other)?
            .ok_or_else(|| std::io::Error::other("Structure run job is unavailable"))?;
        let change = match event.phase {
            RunTaskPhase::Queued => JobChange::Created(job.kind.clone()),
            RunTaskPhase::Started => JobChange::Started(format!("{} started", job.kind)),
            RunTaskPhase::Finished(state) => match state {
                domain::structure::RunState::Succeeded | domain::structure::RunState::Partial => {
                    JobChange::Completed(format!("{} completed", job.kind))
                }
                domain::structure::RunState::Cancelled => {
                    JobChange::Cancelled(format!("{} cancelled", job.kind))
                }
                _ => JobChange::Failed(format!("{} failed", job.kind)),
            },
        };
        publish_application_event(
            Some(events.as_ref()),
            ApplicationEvent::Job {
                case_id: event.owner.key.case_id.clone(),
                job_id: event.job.0.clone(),
                change,
            },
        )
    }

    fn timeline_policy(&self) -> TimelineProjectionPolicy {
        self.timeline_policy
    }

    fn analysis_runtime(&self) -> analysis_core::analysis_service::AnalysisSourceReadRuntime {
        use analysis_core::analysis_service::AnalysisSourceReadRuntime;

        let runtime = match &self.bitlocker {
            BitLockerReaderPort::Unavailable => AnalysisSourceReadRuntime::default(),
            BitLockerReaderPort::Registered { registry, .. } => {
                AnalysisSourceReadRuntime::with_bitlocker_runtime(Arc::clone(registry))
            }
        };
        match &self.analysis_plugins {
            Some(plugins) => runtime.with_plugins(plugins.clone()),
            None => runtime,
        }
    }

    fn import_profiler(&self) -> Option<import_core::native_catalog_service::ImportProfiler> {
        self.import_profiler.clone()
    }

    fn import_events(
        &self,
    ) -> Option<Arc<dyn import_core::native_catalog_service::ImportEventSink + Send>> {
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
