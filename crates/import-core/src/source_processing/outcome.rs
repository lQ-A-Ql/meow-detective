use persistence_sqlite::repositories::processing_phase_repo::{
    ProcessingPhase, ProcessingPhaseState,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DerivedFinalizationPhaseOutcome {
    pub phase: ProcessingPhase,
    pub state: ProcessingPhaseState,
    pub stats_json: String,
    pub error: Option<String>,
}
