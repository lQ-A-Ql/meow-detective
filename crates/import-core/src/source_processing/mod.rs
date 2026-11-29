use domain::{CaseId, DataSourceId};
use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};

pub(crate) mod artifact_execution;
mod artifacts;
mod coordinator;
pub(crate) mod fingerprint;
mod graph;
mod outcome;
mod phase_execution;
mod phase_runner;
mod platform;
mod projections;

pub use coordinator::finalize_derived_source;
pub use fingerprint::catalog_phase_is_current;
pub use outcome::{DerivedFinalizationPhaseOutcome, DerivedFinalizationReport};
pub use phase_runner::{
    heartbeat_record, PhaseClaim, ProcessingPhaseAttempt, ProcessingPhaseHeartbeat,
    ProcessingPhaseRunner,
};

struct DerivedSourceContext<'a> {
    case_conn: &'a rusqlite::Connection,
    case_root: &'a Path,
    case_id: &'a CaseId,
    data_source_id: &'a DataSourceId,
    cancel_token: &'a Arc<AtomicBool>,
}

#[cfg(test)]
#[path = "../../tests/unit/source_processing.rs"]
mod tests;
