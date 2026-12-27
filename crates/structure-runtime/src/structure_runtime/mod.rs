mod activity;
mod analysis;
pub(crate) mod analysis_inputs;
pub(crate) mod analysis_pages;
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
pub(crate) mod goal_requirements;
mod investigation_task;
mod lineage_completion;
mod lineage_recovery;
pub(crate) mod namespace_file_verifier;
mod namespace_run;
pub(crate) mod native_catalog;
pub(crate) mod native_ceph;
pub(crate) mod native_discovery;
mod native_output;
pub(crate) mod native_processing;
pub(crate) mod native_read_trace;
mod native_result;
pub(crate) mod native_topology;
pub(crate) mod native_unlocked_catalog;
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
pub(crate) mod run_resources;
mod stored_output;
pub(crate) mod target_control;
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
    AnalysisExecutionPort, RunLifecyclePort, RunTaskCompletion, RunTaskEvent, RunTaskPhase,
    RunTelemetryPort, RuntimeCapabilityPort, VolumeRegistrationPort,
};
pub(crate) use coordinator::run_validated;
pub use coordinator::{
    run, run_with_projection_lease, RuntimeReport, RuntimeStart, RuntimeWindowStats,
};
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

pub use analysis_pages::{AnalysisPageManifest, CandidateInput, CandidatePage, GuestInputPage};

pub use goal_requirements::{
    bootstrap_goal_report, guard_goal_publication, register_requested_analysis,
    requested_layer_analysis_seeds, validate_analysis_profiles, AnalysisProfileError,
    AnalysisRegistrationRequirements,
};

pub use namespace_file_verifier::{NamespaceFileVerificationError, NamespaceFileVerifier};

pub use native_catalog::{
    catalog_namespace_seed, catalog_namespace_target, native_catalog_activity,
    published_source_seed, register_native_catalog, register_published_catalog,
    validate_capabilities as validate_native_catalog_capabilities,
    validate_result as validate_native_namespace_result, NativeCatalogInput, NativeNamespacePage,
    NativeNamespacePages, NativeNamespaceResult, PublishedCatalogPublication,
    PublishedCatalogResult, NATIVE_CATALOG_ADAPTER, NATIVE_CATALOG_NAMESPACE_ROLE,
    NATIVE_CATALOG_OPERATION, NATIVE_CATALOG_SOURCE_ROLE, NATIVE_CATALOG_VERSION,
    NATIVE_PUBLISHED_SOURCE_ROLE,
};

pub use native_ceph::{
    catalog_ceph_seed, rbd_plan_target, register_native_ceph, NativeCephDiscovery,
    NativeCephInventory, NativeCephKvState, NativeCephResult, NativeCephSourceEvidence,
    NativeRbdPlan, NativeRbdPublication, NATIVE_CEPHFS_PRESENCE_ROLE, NATIVE_CEPHFS_PUBLISHED_ROLE,
    NATIVE_CEPH_PUBLISHED_ROLE, NATIVE_CEPH_RBD_PLAN_ROLE, NATIVE_CEPH_SOURCE_ROLE,
    NATIVE_CEPH_VERSION,
};

pub use native_discovery::{
    catalog_input_bindings, load_catalog_probe, native_source_seed, register_native_discovery,
    DerivedPublicationResult, NativeCatalogProbeInput, NativeCatalogPublication,
    NativeInputBinding, NativeObservationKind, NativeObservationResult, NativePlanReference,
    NativeStoragePlan, BLUESTORE_CANDIDATE_ROLE, FILESYSTEM_CANDIDATE_ROLE, NATIVE_ADAPTER_VERSION,
    NATIVE_SOURCE_ROLE, STORAGE_MEMBER_ROLE,
};

pub use native_processing::{
    register_selected_native_processing, NativeProcessingInput, NativeProcessingSelection,
    NativeProcessingSettings, NATIVE_PROCESSING_ADAPTER, NATIVE_PROCESSING_VERSION,
};

pub use native_read_trace::{
    NativeTraceCursor, NativeTraceError, NativeTraceFactory, NativeTraceManifest,
    NativeTraceOutcome, NativeTracePage, NativeTraceReader, NativeTraceRecord,
    VerifiedNativeTracePage, VerifiedNativeTracePlan,
};

pub use native_topology::{register_native_topology, NATIVE_TOPOLOGY_ADAPTER};

pub use native_unlocked_catalog::{
    catalog_error as unlocked_catalog_error, UnlockedCatalogParameters, UnlockedCatalogResult,
    UNLOCKED_CATALOG_ADAPTER, UNLOCKED_CATALOG_OPERATION, UNLOCKED_CATALOG_ROLE,
    UNLOCKED_CATALOG_VERSION,
};

pub use run_resources::{RunResourceError, RunResources};

pub use target_control::{
    bootstrap_failed_targets, prepare_attempt_selection, ActivityCancellation, ActivityConsumers,
    CancellationChanges, DemandPlan, PersistedTargetControl, PublicationDemand, TargetConsumers,
    TargetControlError, TargetControlResult,
};
