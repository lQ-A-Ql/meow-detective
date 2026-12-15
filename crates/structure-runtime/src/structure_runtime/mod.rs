mod activity;
mod analysis;
pub(crate) mod analysis_inputs;
pub mod analysis_pages;
mod analysis_result;
mod binding_window;
mod capability_port;
mod completed_dependencies;
mod completion_fence;
mod coordinator;
mod coordinator_discovery;
mod coordinator_drive;
mod coordinator_work;
mod dag;
mod execution;
pub(crate) mod frontier;
pub mod goal_requirements;
mod investigation_task;
mod lineage_completion;
mod lineage_recovery;
pub mod namespace_file_verifier;
mod namespace_run;
pub mod native_catalog;
pub mod native_ceph;
pub mod native_discovery;
mod native_output;
pub mod native_processing;
pub mod native_read_trace;
mod native_result;
pub mod native_topology;
pub mod native_unlocked_catalog;
mod output_recovery;
mod persistence;
mod proof;
mod proof_state;
mod read_plan_proof;
pub(crate) mod readiness;
mod recovery_inputs;
mod registered;
mod registry;
mod report;
mod report_availability;
mod report_targets;
pub mod run_resources;
mod stored_output;
pub mod target_control;
mod window;
mod window_archive;
mod window_availability;
mod workers;

pub use activity::{source_scope_id, ActivityDefinition, RuntimeError};
pub use analysis::{
    analysis_source_seeds, register_layer_analysis, LayerAnalysisProfile, LayerAnalysisResult,
};
pub(crate) use analysis_inputs::match_inputs;
pub use analysis_inputs::{
    AnalysisInputError, AnalysisInputMatch, AnalysisInputRequirement, MinimumIntegrity,
};
pub use capability_port::{
    AnalysisExecutionPort, RunLifecyclePort, RunTaskEvent, RunTaskPhase, RunTelemetryPort,
    RuntimeCapabilityPort, VolumeRegistrationPort,
};
pub(crate) use coordinator::run_validated;
pub use coordinator::{run, RuntimeReport, RuntimeStart, RuntimeWindowStats};
pub(crate) use dag::ActivityDag;
pub use domain::structure::ActivitySubject;
pub use execution::{ActivityOutput, ExecutionContext};
pub use frontier::{BindingPrerequisite, CapabilityEntry, FrontierError, FrontierResource};
pub use namespace_run::{
    NamespaceRun, NamespaceRunError, NamespaceRunMode, NamespaceRunReport, NamespaceRunRequest,
};
pub use native_result::NativeActivityResult;
pub use proof::ActivityProof;
pub use proof_state::proof_failure as classify_input_error;
pub use registered::{registered_registry, registered_source_seed};
pub(crate) use registry::SourceBindingQueries;
pub use registry::{
    BindingContext, BindingDecision, BindingPage, ExecutableDescriptor, ExecutableRegistry,
    StructureOperation,
};
