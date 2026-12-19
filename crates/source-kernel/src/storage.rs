//! Artifact storage, case manifests, and derived-source processing state.

pub use crate::artifact_storage_service::{
    create_reference, read_object, release_reference, write_file, write_object, ArtifactObject,
    ArtifactReference, ArtifactReferenceRequest, ArtifactStorageServiceError,
};
pub use crate::derived_source_catalog::{
    catalog_fingerprint, load_catalog_fingerprint, processing_phase_fingerprint,
    CATALOG_MATERIALIZER_VERSION, CATALOG_POLICY_VERSION, CATALOG_SCHEMA_DEPENDENCY,
    PROCESSING_PHASE_VERSION,
};
pub use crate::processing_phase_service::recover_interrupted_processing_phases;
pub use crate::storage_manifest::{
    initialize_case, validate_case, StorageManifest, StorageManifestError, STORAGE_FORMAT_VERSION,
    STORAGE_MANIFEST_FILE,
};
pub use crate::structure_run_status::run_reference;

pub use crate::step_recorder::{
    compute_case_state_hash, record_step, CaseStepInput, StepRecorderError,
};
