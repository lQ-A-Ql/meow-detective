mod catalog;
mod preview;
mod service;

pub use catalog::{children, jump, metadata, rows, source_rows, tree, EvidenceContext};
pub use evidence_access::file_service::{
    clear_e01_reader_cache_for_case, CaseFileExtractionRequest, FileExtractionDestinationScope,
    FileExtractionProgressPhase, FileExtractionProgressUpdate, HexScanOutcome, HexScanProgress,
};
pub use service::EvidenceService;
pub use service::FileServiceError;
pub use service::PreviewRuntimeRegistry;
pub use service::{recent, rename, resolve_managed_export_destination, sources};

pub use crate::nested_evidence_service::{
    list_for_parent, register_fixed_vhd_range, NestedEvidenceError, NestedEvidenceMaterialized,
};

pub use crate::storage_range_service::{get_storage_range_plan, StorageRangeServiceError};

pub use crate::storage_recovery_service::{
    repair_operation, scan_case, scan_case_preflight, RecoveryDisposition, StorageRecoveryError,
    StorageRecoveryItem, StorageRecoveryReport,
};

pub use crate::carving_service::{
    export_carved_artifact, read_carved_artifact_range, search_carved_artifacts, CarvingError,
};
