use persistence_sqlite::repositories::ProcessingPhase;
use persistence_sqlite::repositories::ProcessingPhaseState;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DerivedFinalizationPhaseOutcome {
    pub phase: ProcessingPhase,
    pub state: ProcessingPhaseState,
    pub stats_json: String,
    pub error: Option<String>,
}
