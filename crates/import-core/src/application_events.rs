use domain::analysis_query::AnalysisExtractionProgressDto;
use domain::capability::{CapabilityKind, CapabilityState};
use domain::structure_query::RunSignal;

#[derive(Debug, Clone)]
pub enum JobChange {
    Created(String),
    Started(String),
    Completed(String),
    Failed(String),
    Cancelled(String),
}

#[derive(Debug, Clone)]
pub enum ApplicationEvent {
    Job {
        case_id: String,
        job_id: String,
        change: JobChange,
    },
    TimelineUpdated {
        case_id: String,
        data_source_id: String,
    },
    CapabilityStatusChanged {
        case_id: String,
        data_source_id: String,
        capability: CapabilityKind,
        state: CapabilityState,
        revision: u64,
        attempt_id: String,
    },
    CapabilityProgress {
        case_id: String,
        data_source_id: String,
        capability: CapabilityKind,
        attempt_id: String,
        done: u64,
        total: Option<u64>,
        phase: String,
    },
    AnalysisExtractionProgress(AnalysisExtractionProgressDto),
    StructureRunChanged(RunSignal),
}

pub trait ApplicationEventSink: Send + Sync {
    fn emit(&self, event: &ApplicationEvent) -> std::io::Result<()>;
}

pub fn publish_application_event(
    sink: Option<&dyn ApplicationEventSink>,
    event: ApplicationEvent,
) -> std::io::Result<()> {
    if let Some(sink) = sink {
        sink.emit(&event)?;
    }
    Ok(())
}
