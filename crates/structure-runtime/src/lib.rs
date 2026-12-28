#![cfg_attr(not(test), deny(clippy::unwrap_used))]

//! Persisted structure requests, execution, scoped control and evidence queries.

mod evidence_lineage;
pub mod evidence_lineage_service;
pub mod intake;
mod linux_cluster;
pub use linux_cluster::{get_linux_evidence_set_summary, list_linux_evidence_sets};
mod native_processing_service;
mod opaque_cursor;
mod postprocess_timing;
mod run_recovery;
pub mod runs;
mod structure_import_service;
mod structure_intake_service;
mod structure_run_control_service;
mod structure_run_event_service;
mod structure_run_query_service;
mod structure_run_service;
pub mod structure_runtime;
mod timeline_projection;

pub use structure_runtime::{
    ActivityDefinition, AnalysisExecutionPort, CapabilityEntry, ExecutableRegistry,
    RunLifecyclePort, RunTaskCompletion, RunTaskEvent, RunTaskPhase, RunTelemetryPort,
    RuntimeCapabilityPort, RuntimeError, VolumeRegistrationPort,
};

#[cfg(test)]
#[path = "../tests/unit/mod.rs"]
mod tests;
