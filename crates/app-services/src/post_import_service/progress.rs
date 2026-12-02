use std::{
    collections::BTreeMap,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

use domain::structure::RunState;
use import_core::{
    application_events::{publish_application_event, ApplicationEventSink},
    native_processing_service::NativeProcessingProgress,
};
use source_kernel::task_runtime::progress::TaskProgressReporter;
use transport::{
    dto::{
        AnalysisExtractionProgressDto, TaskProgressDto, TaskProgressStateDto as State,
        TaskProgressUnitDto as Unit, TaskProgressWorkDto as Step, TaskStageKeyDto as Stage,
    },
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
    state: Mutex<ProgressState>,
    error: Mutex<Option<std::io::Error>>,
}

struct ProgressState {
    reporter: TaskProgressReporter,
    categories: BTreeMap<String, (u64, u64)>,
    timeline_step: Option<Step>,
    analysis_started: bool,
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
            state: Mutex::new(ProgressState {
                reporter: TaskProgressReporter::for_capability(
                    &work.job.0,
                    &work.owner.key.case_id,
                    &work.source,
                    work.kind == super::ExecutableCapability::Artifacts,
                ),
                categories: BTreeMap::new(),
                timeline_step: None,
                analysis_started: false,
            }),
            error: Mutex::new(None),
        }
    }

    pub(super) fn start(&self) {
        self.task(self.state.lock().unwrap().reporter.start(Stage::Prepare));
    }

    pub(super) fn publish(&self) {
        let mut state = self.state.lock().unwrap();
        let phase = if self.capability == "artifacts" {
            Stage::Analyze
        } else {
            Stage::Index
        };
        self.task(state.reporter.finish_stage(Stage::Prepare, false));
        self.task(state.reporter.finish_stage(phase, false));
        self.task(state.reporter.start(Stage::Publish));
    }

    pub(super) fn finish(&self, state: RunState) {
        let state = match state {
            RunState::Succeeded => State::Completed,
            RunState::Partial => State::Partial,
            RunState::Cancelled => State::Cancelled,
            _ => State::Failed,
        };
        self.task(self.state.lock().unwrap().reporter.finish(state));
    }

    pub(super) fn take_error(&self) -> Option<std::io::Error> {
        self.error.lock().unwrap().take()
    }

    fn task(&self, progress: TaskProgressDto) {
        self.emit(
            EventTopic::JobProgress,
            serde_json::to_value(progress).expect("task progress serialization"),
        );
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
        let mut state = self.state.lock().unwrap();
        if !state.analysis_started {
            self.task(state.reporter.finish_stage(Stage::Prepare, false));
            self.task(state.reporter.start(Stage::Analyze));
            state.analysis_started = true;
        }
        state.categories.insert(
            progress.category.clone(),
            (progress.processed_candidates, progress.total_candidates),
        );
        let done = state.categories.values().map(|(done, _)| *done).sum();
        let total = state.categories.values().map(|(_, total)| *total).sum();
        if let Some(update) = state
            .reporter
            .observe(Stage::Analyze, done, Some(total), Unit::Items)
        {
            self.task(update);
        }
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
        let stage = match step {
            Step::TimelineIdentity | Step::TimelineWorkspace => Stage::Prepare,
            Step::TimelineEvents | Step::TimelineGraphPrepare | Step::TimelineGraph => Stage::Index,
        };
        let phase = match step {
            Step::TimelineIdentity => "identity",
            Step::TimelineWorkspace => "workspace",
            Step::TimelineEvents => "events",
            Step::TimelineGraphPrepare => "graphPrepare",
            Step::TimelineGraph => "graph",
        };
        let mut state = self.state.lock().unwrap();
        if state.timeline_step != Some(step) {
            if stage == Stage::Index {
                self.task(state.reporter.finish_stage(Stage::Prepare, false));
            }
            self.task(state.reporter.start_work(stage, Some(step)));
            self.capability(0, None, phase);
            state.timeline_step = Some(step);
        }
        if let Some(update) = state.reporter.advance_work(done, total, Unit::Items, false) {
            self.task(update);
            self.capability(done, total, phase);
        }
    }
}
