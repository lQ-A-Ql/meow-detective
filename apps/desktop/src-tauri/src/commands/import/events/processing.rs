use app_services::structure_run_capabilities::NativeProcessingProgress;
use transport::dto::{AnalysisExtractionProgressDto, TaskProgressWorkDto};
use transport::proto::meow::events::{lifecycle::v1 as life, v1::event_frame::Payload};

use super::TauriImportEventSink;
use crate::events::event_bridge;

impl NativeProcessingProgress for TauriImportEventSink {
    fn run_changed(&self, signal: &transport::dto::StructureRunSignalDto) {
        *self.attempt.lock().expect("import attempt lock") = Some(signal.attempt_id.clone());
        if let Err(error) = event_bridge::emit_event(
            &self.app,
            Payload::StructureRunChanged(crate::events::codec::structure(signal)),
        ) {
            tracing::warn!(%error, "Failed to emit structure run change");
        }
    }

    fn analysis(&self, progress: AnalysisExtractionProgressDto) {
        event_bridge::emit_analysis_extraction_progress(&self.app, &progress);
    }

    fn timeline(
        &self,
        case_id: &str,
        source_id: &str,
        work: TaskProgressWorkDto,
        done: u64,
        total: Option<u64>,
    ) {
        let phase = match work {
            TaskProgressWorkDto::TimelineIdentity => "identity",
            TaskProgressWorkDto::TimelineWorkspace => "workspace",
            TaskProgressWorkDto::TimelineEvents => "events",
            TaskProgressWorkDto::TimelineGraphPrepare => "graphPrepare",
            TaskProgressWorkDto::TimelineGraph => "graph",
        };
        let attempt_id = self
            .attempt
            .lock()
            .expect("import attempt lock")
            .clone()
            .expect("timeline work requires a running import attempt");
        let payload = life::CapabilityProgress {
            case_id: case_id.into(),
            data_source_id: source_id.into(),
            capability: transport::proto::meow::capability::v1::CapabilityKind::Timeline as i32,
            attempt_id,
            done,
            total,
            phase: phase.into(),
        };
        if let Err(error) =
            event_bridge::emit_event(&self.app, Payload::CapabilityProgress(payload))
        {
            tracing::warn!(%error, "Failed to emit native timeline progress");
        }
    }
}
