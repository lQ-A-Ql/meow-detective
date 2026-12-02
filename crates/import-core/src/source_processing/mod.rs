pub(crate) mod artifact_execution;
pub(crate) mod fingerprint;
mod outcome;
mod phase_runner;

pub use fingerprint::catalog_phase_is_current;
pub use phase_runner::{
    PhaseClaim, ProcessingPhaseAttempt, ProcessingPhaseHeartbeat, ProcessingPhaseRunner,
};

#[cfg(test)]
#[path = "../../tests/unit/source_processing.rs"]
mod tests;
