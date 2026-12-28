mod catalog;
mod preview;
mod service;

pub use catalog::{children, jump, metadata, rows, source_rows, tree, EvidenceContext};
pub use evidence_access::file_service::{
    clear_e01_reader_cache_for_case, get_data_sources_for_case as sources,
    get_recent_objects_for_case as recent, resolve_managed_export_destination,
    CaseFileExtractionRequest, FileExtractionDestinationScope, FileExtractionProgressPhase,
    FileExtractionProgressUpdate, HexScanOutcome, HexScanProgress,
};
pub use service::rename;
pub use service::EvidenceService;
pub use service::FileServiceError;
pub use service::PreviewRuntimeRegistry;

pub use crate::nested_evidence_service::{
    register_fixed_vhd_range, NestedEvidenceError, NestedEvidenceMaterialized,
};

pub use crate::storage_range_service::{get_storage_range_plan, StorageRangeServiceError};

pub use crate::storage_recovery_service::{
    repair_operation, scan_case, scan_case_preflight, RecoveryDisposition, StorageRecoveryError,
    StorageRecoveryItem, StorageRecoveryReport,
};

pub use crate::carving_service::{
    export_carved_artifact, read_carved_artifact_range, search_carved_artifacts, CarvingError,
};

#[cfg(feature = "bolt-worker")]
pub use evidence_access::bolt_reader_service::bolt_worker_exit_code;
pub use evidence_access::bolt_reader_service::register_host_worker;
pub use evidence_access::datasource_service::list_local_disks;
pub use evidence_access::digest_service::list_digest_results;
#[cfg(feature = "mount")]
pub use mount_services::{
    record_image_unmount_audit, record_logical_mount_audit, record_physical_mount_audit,
    MountReadPolicy, MountRegistry, MountRegistryError, MountService, MountServiceError,
    PhysicalMountRegistry, PhysicalMountRegistryError, PreparedPhysicalMount,
};
pub use source_reconstruction::deleted_recovery::{
    list_deleted_recoveries, search_deleted_recoveries_by_hash, DeletedRecoveryContext,
};
pub use structure_runtime::evidence_lineage_service::EvidenceLineageService;
