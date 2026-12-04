use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex,
};

use import_core::{
    application_events::{publish_application_event, ApplicationEventSink},
    native_processing_service::NativeProcessingProgress,
};
use transport::{
    dto::{AnalysisExtractionProgressDto, TaskProgressWorkDto as Step},
    events::EventTopic,
};

use super::worker::Work;

pub(super) struct CapabilityProgress {
    work: Work,
    events: Option<Arc<dyn ApplicationEventSink>>,
    case_id: String,
    source_id: String,
    capability: String,
    cancel: Arc<AtomicBool>,
    error: Mutex<Option<std::io::Error>>,
}

impl CapabilityProgress {
    pub(super) fn new(work: &Work, cancel: Arc<AtomicBool>) -> Self {
        Self {
            work: work.clone(),
            events: work.runtime.events.clone(),
            case_id: work.owner.key.case_id.clone(),
            source_id: work.source.clone(),
            capability: work.kind.wire().into(),
            cancel,
            error: Mutex::new(None),
        }
    }

    pub(super) fn take_error(&self) -> Option<std::io::Error> {
        self.error.lock().unwrap().take()
    }

    fn capability(&self, done: u64, total: Option<u64>, phase: &str) {
        let mut payload = serde_json::json!({
            "caseId": self.case_id,
            "dataSourceId": self.source_id,
            "capability": self.capability,
            "done": done,
            "phase": phase,
        });
        if let Some(total) = total {
            payload["total"] = total.into();
        }
        self.emit(EventTopic::CapabilityProgress, payload);
    }

    fn emit(&self, topic: EventTopic, payload: serde_json::Value) {
        let mut error = self.error.lock().unwrap();
        if error.is_some() {
            return;
        }
        if let Err(cause) = publish_application_event(self.events.as_deref(), topic, payload) {
            *error = Some(cause);
            self.cancel.store(true, Ordering::Release);
        }
    }

    fn active(&self) {
        let result =
            source_kernel::connection::open_existing_case_db(&self.work.root.join("app.db"))
                .map_err(super::PostImportError::from)
                .and_then(|connection| super::result::active(&connection, &self.work));
        if let Err(cause) = result {
            let mut error = self.error.lock().unwrap();
            if error.is_none() {
                *error = Some(std::io::Error::other(cause.to_string()));
                self.cancel.store(true, Ordering::Release);
            }
        }
    }
}

impl NativeProcessingProgress for CapabilityProgress {
    fn run_changed(&self, signal: &transport::dto::StructureRunSignalDto) {
        if signal.scope == transport::dto::StructureRunSignalScopeDto::Run {
            self.active();
        }
        self.emit(
            EventTopic::StructureRunChanged,
            serde_json::to_value(signal).expect("run signal serialization"),
        );
    }

    fn analysis(&self, progress: AnalysisExtractionProgressDto) {
        self.capability(
            progress.processed_candidates,
            Some(progress.total_candidates),
            &progress.label,
        );
        self.emit(
            EventTopic::AnalysisExtractionProgress,
            serde_json::to_value(progress).expect("analysis progress serialization"),
        );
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
