use persistence_sqlite::repositories::ProcessingPhase;
use persistence_sqlite::repositories::ProcessingPhaseState;

pub(crate) mod artifact_execution;
pub(crate) mod fingerprint;
mod phase_runner;

pub use fingerprint::catalog_phase_is_current;
pub use phase_runner::{
    PhaseClaim, ProcessingPhaseAttempt, ProcessingPhaseHeartbeat, ProcessingPhaseRunner,
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DerivedFinalizationPhaseOutcome {
    pub phase: ProcessingPhase,
    pub state: ProcessingPhaseState,
    pub stats_json: String,
    pub error: Option<String>,
}

#[cfg(test)]
#[path = "../../tests/unit/source_processing.rs"]
mod tests;
