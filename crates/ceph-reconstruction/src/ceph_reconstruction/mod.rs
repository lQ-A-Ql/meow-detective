mod cephfs;
mod cephfs_presence;
mod cephfs_presence_bindings;
mod cephfs_presence_storage;
mod cephfs_presence_validation;
mod cephfs_source;
mod cluster_evidence;
mod derived_reader;
mod derived_runtime;
mod native_observations;
mod object_version;
mod osdmap_evidence;
mod pool_evidence;
mod rados_provider;
mod rados_reader;
mod rbd_catalog;
mod rbd_image;
mod rbd_provider;
mod rbd_reader;
mod rbd_service;
mod source_bound_lvm;

pub const STRICT_RBD_REPLICA_COUNT: usize = 3;
pub use object_version::{
    bind_ceph_object_version, bind_ceph_object_version_in_tx, cephfs_native_object_id,
    rbd_native_object_id,
};

pub use cephfs::{
    bind_cephfs_descriptors, discover_cephfs_journal_ranks, inventory_cephfs_metadata_pool,
    merge_cephfs_metadata_inventories, persist_cephfs_journal_replay, replay_cephfs_journal,
    sparse_extent_proof_sha256, CephFsBindingError, CephFsDataObjectCacheKey, CephFsDataObjectRead,
    CephFsDataRangeReader, CephFsDescriptor, CephFsDescriptorState, CephFsFileDataContent,
    CephFsFileDataDescriptor, CephFsFileDataRange, CephFsFileDataReadError, CephFsInventoryError,
    CephFsJournalDiscoveryError, CephFsJournalFramingStatus, CephFsJournalNamespaceStopReason,
    CephFsJournalPersistenceError, CephFsJournalPersistenceOutcome, CephFsJournalRankCandidate,
    CephFsJournalReplay, CephFsJournalReplayError, CephFsJournalReplayEvent,
    CephFsJournalReplayLimits, CephFsJournalSourceSpan, CephFsJournalStopReason, CephFsMapEvidence,
    CephFsMapProvenance, CephFsMergedMetadataInventory, CephFsMergedMetadataObject,
    CephFsObjectLocator, CephFsObjectMetadata, CephFsObjectProvenance, CephFsObjectRange,
    CephFsObjectRangeReader, CephFsObjectReadError, CephFsObjectReadProvenance, CephFsObjectSource,
    CephFsPoolBinding, CephFsPoolEvidence, CephFsPoolProvenance, CephFsPoolRole, CephFsRankBinding,
    CephFsSparseExtentProof, SourceDbCephFsObjectReader, CEPHFS_DATA_LOCATOR_VERSION,
    CEPHFS_HEAD_SNAP_HEX, MAX_CEPHFS_INLINE_DATA_LENGTH, MAX_CEPHFS_OBJECT_RANGE_LENGTH,
};
pub use cephfs_presence::{
    assess_cephfs_presence, assess_cephfs_presence_for_scope, CephFsFilesystemPresenceRecord,
    CephFsMapPresenceSnapshot, CephFsMdsFilesystemPresenceRecord, CephFsMdsMapPresenceSnapshot,
    CephFsPresenceAssessment, CephFsPresenceDiagnostic, CephFsPresenceError,
    CephFsPresenceEvidence, CephFsPresenceMapKind, CephFsPresenceState, FSMAP_PRESENCE_KEY,
    MDSMAP_PRESENCE_KEY,
};
pub use cephfs_presence_storage::read_presence_evidence as read_cephfs_presence_evidence;
pub use cephfs_source::{
    materialize_cephfs_source, verify_cephfs_published_source,
    verify_cephfs_published_source_for_presence, CephFsEvidenceReader, CephFsSourceError,
    CephFsSourceMaterializationRequest, CephFsSourceResult, MaterializedCephFsSource,
};
pub use cephfs_source::{open_cephfs_file_reader, CephFsFileReadRequest, PreparedCephFsFileReader};
pub use cluster_evidence::{
    assess_inventory_coverage, InventoryCoverageReport, InventoryCoverageState, InventoryEvidence,
    PoolReplicaEvidence, RbdReplicaPolicy, ReplicaIdentity, ReplicaPolicyError,
};
pub use derived_reader::{open_derived_rbd_reader, DerivedRbdReaderError};
pub use derived_runtime::open_observed_derived_rbd_reader;
pub use derived_runtime::{
    build_derived_rbd_runtime, build_derived_rbd_runtime_bound, load_lineage_fingerprint,
    DerivedRbdRuntime,
};
pub use osdmap_evidence::{evidence_is_present, validate_inventory_membership};
pub use pool_evidence::{resolve_rbd_replica_policy, LoadedClusterPolicyEvidence};
pub use rados_provider::SharedRadosObjectProvider;
pub use rados_provider::{
    BluestoreDeviceOpener, FilesystemBluestoreDeviceOpener, RadosProviderError,
    RadosProviderReadMetrics, RadosReplicaSource, SourceDbRadosObjectProvider,
};
pub use rados_reader::{RadosObjectReader, RadosReadError};
pub use rbd_catalog::{
    discover_rbd_image, discover_rbd_images, RbdCatalogError, RbdImageDescriptor,
};
pub use rbd_image::{
    build_rbd_head_layout, detect_rbd_image_filesystem, open_rbd_head_image, RbdImageError,
};
pub use rbd_provider::{
    RbdObjectProvider, RbdObjectProviderError, RbdObjectReadOutcome, RbdObjectReadRequest,
};
pub use rbd_reader::{
    RbdEvidenceReader, RbdReadContext, RbdReadError, RBD_FEATURES_ALL, RBD_FEATURE_DATA_POOL,
    RBD_FEATURE_DEEP_FLATTEN, RBD_FEATURE_DIRTY_CACHE, RBD_FEATURE_EXCLUSIVE_LOCK,
    RBD_FEATURE_FAST_DIFF, RBD_FEATURE_JOURNALING, RBD_FEATURE_LAYERING, RBD_FEATURE_MIGRATING,
    RBD_FEATURE_NON_PRIMARY, RBD_FEATURE_OBJECT_MAP, RBD_FEATURE_OPERATIONS,
    RBD_FEATURE_STRIPINGV2, RBD_OPERATION_FEATURE_CLONE_CHILD, RBD_OPERATION_FEATURE_CLONE_PARENT,
    RBD_OPERATION_FEATURE_GROUP, RBD_OPERATION_FEATURE_SNAP_TRASH,
};
pub use rbd_service::{
    detect_rbd_image_from_source_dbs, detect_rbd_image_from_source_dbs_with_policy,
    discover_rbd_image_from_case_storage, discover_rbd_images_from_case_storage,
    discover_rbd_images_from_source_dbs, discover_rbd_images_from_source_dbs_unbound,
    discover_rbd_images_from_source_dbs_with_policy, find_rbd_header_from_case_storage,
    RbdReconstructionError,
};
pub use source_bound_lvm::{
    open_source_bound_bluestore_lvm, BoundEvidenceOpenError, FilesystemEvidenceOpener,
    NeedReassociateReason, SourceBoundEvidenceOpener, SourceBoundLvmError,
};
