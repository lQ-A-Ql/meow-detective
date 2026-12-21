//! Trusted runtime-only reader access configured by the application owner.

use std::sync::Arc;

use domain::structure::StructureRequest;
use evidence_access::{
    bitlocker_runtime::BitLockerUnlockRegistry, file_service::PreviewRuntimeRegistry,
};
use import_core::pipeline::publish_application_event;
use import_core::pipeline::ApplicationEvent;
use import_core::pipeline::ApplicationEventSink;
use import_core::pipeline::JobChange;
use persistence_sqlite::{CaseReadAccess, CaseWriteSession};
use structure_runtime::{
    AnalysisExecutionPort, CapabilityEntry, ExecutableRegistry, RunLifecyclePort,
    RunTaskCompletion, RunTaskEvent, RunTaskPhase, RunTelemetryPort, RuntimeError,
    VolumeRegistrationPort,
};

use crate::bitlocker_service::catalog::BitLockerReaderPort;

use structure_runtime::runs::TimelineProjectionPolicy;

#[derive(Clone, Default)]
struct RunTelemetryConfig {
    processing_progress: Option<Arc<dyn structure_runtime::runs::NativeProcessingProgress>>,
    import_events: Option<Arc<dyn import_core::catalog::ImportEventSink + Send>>,
    import_profiler: Option<import_core::catalog::ImportProfiler>,
}

#[derive(Clone, Default)]
struct RunExecutionConfig {
    analysis_plugins: Option<analysis_plugins::plugin_loader::PluginLoadReport>,
    timeline_policy: TimelineProjectionPolicy,
}

#[derive(Clone, Default)]
struct RunLifecycleConfig {
    application_events: Option<Arc<dyn ApplicationEventSink>>,
    processing_run: Option<Arc<crate::post_import_service::ProcessingRunLifecycle>>,
    case_projections: Option<crate::cases::CaseProjectionRuntime>,
}

#[derive(Clone)]
pub struct StructureRunCapabilityPort {
    bitlocker: BitLockerReaderPort,
    execution: RunExecutionConfig,
    telemetry: RunTelemetryConfig,
    lifecycle: RunLifecycleConfig,
}

impl StructureRunCapabilityPort {
    pub fn ordinary() -> Self {
        Self {
            bitlocker: BitLockerReaderPort::Unavailable,
            execution: RunExecutionConfig::default(),
            telemetry: RunTelemetryConfig::default(),
            lifecycle: RunLifecycleConfig::default(),
        }
    }

    pub fn with_bitlocker(
        preview: Arc<PreviewRuntimeRegistry>,
        registry: Arc<BitLockerUnlockRegistry>,
    ) -> Self {
        Self {
            bitlocker: BitLockerReaderPort::Registered { preview, registry },
            execution: RunExecutionConfig::default(),
            telemetry: RunTelemetryConfig::default(),
            lifecycle: RunLifecycleConfig::default(),
        }
    }

    pub fn with_processing_progress(
        &self,
        progress: Arc<dyn structure_runtime::runs::NativeProcessingProgress>,
    ) -> Self {
        let mut configured = self.clone();
        configured.telemetry.processing_progress = Some(progress);
        configured
    }

    pub fn with_import_events(
        &self,
        events: Arc<dyn import_core::catalog::ImportEventSink + Send>,
    ) -> Self {
        let mut configured = self.clone();
        configured.telemetry.import_events = Some(events);
        configured
    }

    pub fn with_import_profiler(&self, profiler: import_core::catalog::ImportProfiler) -> Self {
        let mut configured = self.clone();
        configured.telemetry.import_profiler = Some(profiler);
        configured
    }

    pub fn with_timeline_policy(&self, policy: TimelineProjectionPolicy) -> Self {
        let mut configured = self.clone();
        configured.execution.timeline_policy = policy;
        configured
    }

    pub fn with_application_events(&self, events: Arc<dyn ApplicationEventSink>) -> Self {
        let mut configured = self.clone();
        configured.lifecycle.application_events = Some(events);
        configured
    }

    pub fn with_case_projections(&self, runtime: crate::cases::CaseProjectionRuntime) -> Self {
        let mut configured = self.clone();
        configured.lifecycle.case_projections = Some(runtime);
        configured
    }

    pub(crate) fn with_processing_run(
        &self,
        processing: Arc<crate::post_import_service::ProcessingRunLifecycle>,
    ) -> Self {
        let mut configured = self.clone();
        configured.lifecycle.processing_run = Some(processing);
        configured
    }

    pub fn with_plugins(&self, plugins: analysis_plugins::plugin_loader::PluginLoadReport) -> Self {
        let mut configured = self.clone();
        configured.execution.analysis_plugins = Some(plugins);
        configured
    }
}

impl RunLifecyclePort for StructureRunCapabilityPort {
    fn finish_run_task(
        &self,
        connection: &mut CaseWriteSession,
        completion: RunTaskCompletion<'_>,
    ) -> std::io::Result<()> {
        if let Some(processing) = &self.lifecycle.processing_run {
            return processing.finish(connection, completion);
        }
        if let Some(runtime) = &self.lifecycle.case_projections {
            use domain::structure::RunState;
            if matches!(completion.state, RunState::Succeeded | RunState::Partial) {
                let case_id = &completion.owner.key.case_id;
                if let Err(error) = crate::cases::recover_pending_case_projections(
                    runtime,
                    connection,
                    case_id,
                    completion.case_root,
                ) {
                    // The run is already committed. Its durable request remains recoverable.
                    tracing::warn!(%error, "Could not schedule case projection after run");
                }
            }
        }
        self.run_task_event(completion.notification(connection.read()))
    }

    fn run_task_event(&self, event: RunTaskEvent<'_>) -> std::io::Result<()> {
        if let Some(processing) = &self.lifecycle.processing_run {
            return processing.notify(event);
        }
        let Some(events) = &self.lifecycle.application_events else {
            return Ok(());
        };
        let job = persistence_sqlite::repositories::JobRepo::new(&event.connection)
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
}

impl AnalysisExecutionPort for StructureRunCapabilityPort {
    fn timeline_policy(&self) -> TimelineProjectionPolicy {
        self.execution.timeline_policy
    }

    fn analysis_runtime(&self) -> analysis_core::analysis_service::AnalysisSourceReadRuntime {
        use analysis_core::analysis_service::AnalysisSourceReadRuntime;

        let runtime = match &self.bitlocker {
            BitLockerReaderPort::Unavailable => AnalysisSourceReadRuntime::default(),
            BitLockerReaderPort::Registered { registry, .. } => {
                AnalysisSourceReadRuntime::with_bitlocker_runtime(Arc::clone(registry))
            }
        };
        match &self.execution.analysis_plugins {
            Some(plugins) => runtime.with_plugins(plugins.clone()),
            None => runtime,
        }
    }
}

impl RunTelemetryPort for StructureRunCapabilityPort {
    fn import_profiler(&self) -> Option<import_core::catalog::ImportProfiler> {
        self.telemetry.import_profiler.clone()
    }

    fn import_events(&self) -> Option<Arc<dyn import_core::catalog::ImportEventSink + Send>> {
        self.telemetry.import_events.clone()
    }

    fn processing_progress(
        &self,
    ) -> Option<Arc<dyn structure_runtime::runs::NativeProcessingProgress>> {
        self.telemetry.processing_progress.clone()
    }
}

impl VolumeRegistrationPort for StructureRunCapabilityPort {
    fn configure(
        &self,
        connection: persistence_sqlite::CaseReadView<'_>,
        request: &StructureRequest,
        registry: &mut ExecutableRegistry,
        seeds: &mut Vec<CapabilityEntry>,
    ) -> Result<(), RuntimeError> {
        crate::bitlocker_service::catalog::configure(
            &self.bitlocker,
            &connection,
            request,
            registry,
            seeds,
        )
    }
}
