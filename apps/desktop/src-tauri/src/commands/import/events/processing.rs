use app_services::structure_run_capabilities::NativeProcessingProgress;
use transport::{
    dto::{AnalysisExtractionProgressDto, TaskProgressWorkDto},
    events::{EventEnvelope, EventTopic},
};

use super::TauriImportEventSink;
use crate::events::event_bridge;

impl NativeProcessingProgress for TauriImportEventSink {
    fn run_changed(&self, signal: &transport::dto::StructureRunSignalDto) {
        let event = EventEnvelope {
            event_id: uuid::Uuid::new_v4().to_string(),
            topic: EventTopic::StructureRunChanged,
            ts: chrono::Utc::now(),
            payload: signal,
        };
        if let Err(error) = event_bridge::emit_event(&self.app, event.topic.as_str(), &event) {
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
        let mut payload = serde_json::json!({
            "caseId": case_id,
            "dataSourceId": source_id,
            "capability": "timeline",
            "work": work,
            "phase": phase,
            "done": done,
        });
        if let Some(total) = total {
            payload["total"] = total.into();
        }
        let event = EventEnvelope {
            event_id: uuid::Uuid::new_v4().to_string(),
            topic: EventTopic::CapabilityProgress,
            ts: chrono::Utc::now(),
            payload,
        };
        if let Err(error) = event_bridge::emit_event(&self.app, event.topic.as_str(), &event) {
            tracing::warn!(%error, "Failed to emit native timeline progress");
        }
    }
}
