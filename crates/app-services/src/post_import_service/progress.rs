use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, OnceLock,
};

use domain::analysis_query::AnalysisExtractionProgressDto;
use domain::import::TimelineWork as Step;
use import_core::pipeline::publish_application_event;
use import_core::pipeline::ApplicationEvent;
use import_core::pipeline::ApplicationEventSink;
use structure_runtime::runs::NativeProcessingProgress;

use super::lifecycle::Work;

pub(super) struct CapabilityProgress {
    work: Work,
    events: Option<Arc<dyn ApplicationEventSink>>,
    case_id: String,
    source_id: String,
    capability: domain::capability::CapabilityKind,
    cancel: OnceLock<Arc<AtomicBool>>,
    error: Mutex<Option<std::io::Error>>,
}

impl CapabilityProgress {
    pub(super) fn new(work: &Work) -> Self {
        Self {
            work: work.clone(),
            events: work.runtime.events.clone(),
            case_id: work.owner.key.case_id.clone(),
            source_id: work.source.clone(),
            capability: match work.kind {
                super::ExecutableCapability::Timeline => {
                    domain::capability::CapabilityKind::Timeline
                }
                super::ExecutableCapability::Artifacts => {
                    domain::capability::CapabilityKind::Artifacts
                }
                super::ExecutableCapability::Search => domain::capability::CapabilityKind::Search,
            },
            cancel: OnceLock::new(),
            error: Mutex::new(None),
        }
    }

    pub(super) fn bind_cancellation(&self, cancel: &Arc<AtomicBool>) {
        let token = self.cancel.get_or_init(|| Arc::clone(cancel));
        if self.lock_error().is_some() {
            token.store(true, Ordering::Release);
        }
    }

    fn lock_error(&self) -> std::sync::MutexGuard<'_, Option<std::io::Error>> {
        self.error
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    fn cancel(&self) {
        if let Some(cancel) = self.cancel.get() {
            cancel.store(true, Ordering::Release);
        }
    }

    pub(super) fn take_error(&self) -> Option<std::io::Error> {
        self.lock_error().take()
    }

    fn capability(&self, done: u64, total: Option<u64>, phase: &str) {
        self.emit(ApplicationEvent::CapabilityProgress {
            case_id: self.case_id.clone(),
            data_source_id: self.source_id.clone(),
            capability: self.capability,
            attempt_id: self.work.owner.attempt_id.clone(),
            done,
            total,
            phase: phase.into(),
        });
    }

    fn emit(&self, event: ApplicationEvent) {
        let mut error = self.lock_error();
        if error.is_some() {
            return;
        }
        if let Err(cause) = publish_application_event(self.events.as_deref(), event) {
            *error = Some(cause);
            self.cancel();
        }
    }

    fn active(&self) {
        let result = source_kernel::source_db::open_existing_case_read_only(
            &source_kernel::source_db::case_db_path(&self.work.root),
        )
        .map_err(super::PostImportError::from)
        .and_then(|connection| super::result::active(&connection, &self.work));
        if let Err(cause) = result {
            let mut error = self.lock_error();
            if error.is_none() {
                *error = Some(std::io::Error::other(cause.to_string()));
                self.cancel();
            }
        }
    }
}

impl NativeProcessingProgress for CapabilityProgress {
    fn run_changed(&self, signal: &domain::structure_query::RunSignal) {
        if signal.scope == domain::structure_query::RunSignalScope::Run {
            self.active();
        }
        self.emit(ApplicationEvent::StructureRunChanged(signal.clone()));
    }

    fn analysis(&self, progress: AnalysisExtractionProgressDto) {
        self.capability(
            progress.processed_candidates,
            Some(progress.total_candidates),
            &progress.label,
        );
        self.emit(ApplicationEvent::AnalysisExtractionProgress(progress));
    }

    fn timeline(
        &self,
        _case_id: &str,
        _source_id: &str,
        step: Step,
        done: u64,
        total: Option<u64>,
    ) {
        let phase = match step {
            Step::TimelineIdentity => "identity",
            Step::TimelineWorkspace => "workspace",
            Step::TimelineEvents => "events",
            Step::TimelineGraphPrepare => "graphPrepare",
            Step::TimelineGraph => "graph",
        };
        self.capability(done, total, phase);
    }
}
