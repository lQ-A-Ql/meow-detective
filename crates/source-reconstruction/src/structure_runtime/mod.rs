mod activity;
mod activity_registration;
mod analysis;
pub mod analysis_inputs;
mod completion_fence;
mod coordinator;
mod coordinator_drive;
mod coordinator_work;
mod dag;
mod execution;
pub mod frontier;
pub mod namespace_file_verifier;
mod namespace_processing;
mod namespace_run;
mod persistence;
mod proof;
mod proof_state;
mod read_plan_proof;
mod readiness;
mod receipt_storage;
mod registered;
mod registry;
mod report;
pub mod workers;

pub use activity::{source_scope_id, ActivityDefinition, RuntimeError};
pub use analysis::{
    analysis_source_seeds, register_layer_analysis, LayerAnalysisProfile, LayerAnalysisResult,
};
pub use analysis_inputs::{
    match_inputs, AnalysisInputError, AnalysisInputMatch, AnalysisInputRequirement,
    MinimumIntegrity,
};
pub use coordinator::{run, RuntimeReport, RuntimeStart};
pub use dag::ActivityDag;
pub use execution::{ActivityOutput, ExecutionContext};
pub use namespace_processing::{validate_namespace_for_processing, NamespaceProcessingError};
pub use namespace_run::{
    NamespaceRun, NamespaceRunError, NamespaceRunMode, NamespaceRunReport, NamespaceRunRequest,
};
pub use proof::ActivityProof;
pub use proof_state::proof_failure as classify_input_error;
pub use readiness::Readiness;
pub use registered::{registered_registry, registered_source_seed};
pub use registry::{
    BindingContext, BindingDecision, ExecutableDescriptor, ExecutableRegistry, StructureOperation,
};
