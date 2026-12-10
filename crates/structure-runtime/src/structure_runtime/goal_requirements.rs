mod analysis;
mod applicability;
mod archived;
mod bootstrap;
mod completion;
mod consumers;
mod default_metadata;
pub(in crate::structure_runtime) mod input_adapter;
mod layer_inputs;
mod matching;
mod native_scope;
mod outputs;
mod producer;
mod profiles;
mod publication;
mod registration;
mod report_identity;
mod request_identity;
mod seeds;

pub use bootstrap::bootstrap_goal_report;
pub use profiles::{
    validate_analysis_profiles, AnalysisProfileError, AnalysisRegistrationRequirements,
};
pub use publication::guard_goal_publication;
pub use registration::{register_requested_analysis, validate_analysis_registration};
pub use seeds::requested_layer_analysis_seeds;

pub(in crate::structure_runtime) use completion::{collect, ReportInputs};
pub(in crate::structure_runtime) use consumers::analysis_applies;
pub(in crate::structure_runtime) use native_scope::{
    analysis_for_target, selects_native_namespace,
};
pub(in crate::structure_runtime) use outputs::failure_status;
pub(in crate::structure_runtime) use request_identity::RequestIdentity;
