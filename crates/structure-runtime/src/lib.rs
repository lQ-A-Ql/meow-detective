//! Persisted structure requests, execution, scoped control and evidence queries.

pub mod evidence_lineage;
pub mod evidence_lineage_service;
pub mod structure_import_service;
pub mod structure_intake_service;
pub mod structure_run_control_service;
pub mod structure_run_event_service;
pub mod structure_run_query_service;
pub mod structure_run_service;
pub mod structure_runtime;

pub use structure_runtime::{
    ActivityDefinition, AnalysisExecutionPort, CapabilityEntry, ExecutableRegistry,
    RunLifecyclePort, RunTaskEvent, RunTaskPhase, RunTelemetryPort, RuntimeCapabilityPort,
    RuntimeError, VolumeRegistrationPort,
};

#[cfg(test)]
#[path = "../tests/unit/mod.rs"]
mod tests;
