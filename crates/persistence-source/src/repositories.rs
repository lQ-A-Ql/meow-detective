//! Source-scoped detail repositories.
//!
//! These repositories read and write the per-source `source.db` control tables
//! and the sibling `source.fjall` detail store. They are owned by this crate;
//! `persistence-sqlite` keeps only app.db / case-graph.sqlite repositories plus
//! the generic connection and migration utilities.

pub(crate) mod artifact_repo;
pub(crate) mod catalog_file_repo;
pub(crate) mod ceph_fs_namespace_repo;
pub(crate) mod content_index_repo;
pub(crate) mod correlation_repo;
pub(crate) mod file_repo;
pub(crate) mod infrastructure_network_fact_repo;
pub(crate) mod observation_repo;
pub(crate) mod physical_content_repo;
pub(crate) mod record_mapping;
pub(crate) mod staging_repo;
pub(crate) mod systemd_unit_repo;
pub(crate) mod timeline_repo;

pub use staging_repo::StagingRepo;

pub(crate) mod analysis_scan_repo;
pub(crate) mod ceph_bluefs_replay_repo;
pub(crate) mod ceph_bluefs_repo;
pub(crate) mod ceph_bluestore_omap_repo;
pub(crate) mod ceph_bluestore_semantic_repo;
pub(crate) mod ceph_fs_capability_repo;
pub(crate) mod ceph_fs_journal_repo;
pub(crate) mod ceph_fs_metadata_inventory_repo;
pub(crate) mod ceph_fs_namespace_assembly_repo;
pub(crate) mod ceph_osd_device_binding_repo;
pub(crate) mod ceph_osd_repo;
pub(crate) mod ceph_rocksdb_latest_state_repo;
pub(crate) mod ceph_rocksdb_repo;
pub(crate) mod ceph_rocksdb_sst_repo;
pub(crate) mod ceph_rocksdb_wal_repo;
pub(crate) mod deleted_recovery_repo;
pub(crate) mod filesystem_locator_repo;
pub(crate) mod linux_evidence_facts_repo;
pub(crate) mod ntfs_staging_paths;
pub(crate) mod ntfs_staging_repo;
pub(crate) mod source_meta_repo;
pub(crate) mod timeline_projection_repo;

pub(crate) mod datasource_repo;

pub(crate) mod graph_repo;

pub(crate) mod cephfs_projection_ops;

pub(crate) mod timeline_projection_ops;

pub use analysis_scan_repo::{
    AnalysisScanRepo, CleanAnalysisCandidateScan, CompleteAnalysisCandidateScan,
    DiagnosticAnalysisCandidateScan, ANALYSIS_SCAN_REVISION_KEY,
};
pub use artifact_repo::{artifact_record, ArtifactCursorRow, ArtifactRepo, ArtifactSortKey};
pub use catalog_file_repo::{
    assign_partition_index_to_subtree, partition_index, set_partition_index, update_catalog_parent,
    update_catalog_path, upsert_files_with_partition, CatalogFileRepo,
};
pub use ceph_bluefs_replay_repo::{
    CephBluefsDirectoryRecord, CephBluefsFileExtentRecord, CephBluefsFileRecord,
    CephBluefsReplayAggregate, CephBluefsReplayRecord, CephBluefsReplayRepo,
};
pub use ceph_bluefs_repo::{
    CephBluefsAggregate, CephBluefsLogExtentRecord, CephBluefsRepo, CephBluefsSuperblockRecord,
};
pub use ceph_bluestore_omap_repo::{
    canonical_scope_identity, omap_aggregate_sha256,
    validate_replacement as validate_bluestore_omap_replacement, CephBluestoreOmapAggregate,
    CephBluestoreOmapRepo, CephBluestoreOmapScanRecord, CephBluestoreOmapScopeRecord,
    CephBluestoreRbdDirectoryRecord, CephBluestoreRbdHeaderRecord, BLUESTORE_OMAP_DECODE_PROFILE,
    BLUESTORE_OMAP_SCHEMA_VERSION,
};
pub use ceph_bluestore_semantic_repo::{
    canonical_collection_identity, latest_state_set_sha256, object_identity_sha256,
    semantic_aggregate_sha256, validate_replacement as validate_bluestore_semantic_replacement,
    CephBluestoreBlobRecord, CephBluestoreChecksumChunkRecord, CephBluestoreCollectionRecord,
    CephBluestoreLogicalExtentRecord, CephBluestoreObjectCandidate,
    CephBluestoreObjectInventoryEntry, CephBluestoreObjectInventoryPage,
    CephBluestoreObjectPageCursor, CephBluestoreObjectReadPlan, CephBluestoreObjectRecord,
    CephBluestoreOnodeShardRecord, CephBluestorePhysicalExtentRecord, CephBluestoreReadPlanSession,
    CephBluestoreSemanticAggregate, CephBluestoreSemanticRepo, CephBluestoreSemanticScanRecord,
    CephBluestoreSharedBlobRecord, CephBluestoreSharedBlobRefRecord, CephBluestoreSuperRecord,
    BLUESTORE_SEMANTIC_DECODE_PROFILE, BLUESTORE_SEMANTIC_SCHEMA_VERSION,
    MAX_OBJECT_INVENTORY_PAGE_SIZE,
};
pub use ceph_fs_capability_repo::{CephFsSourceCapabilityRecord, CephFsSourceCapabilityRepo};
pub use ceph_fs_journal_repo::{
    cephfs_journal_input_sha256, cephfs_journal_map_provenance_sha256,
    cephfs_journal_projection_sha256, cephfs_journal_u64_hex, validate_cephfs_journal_projection,
    CephFsJournalEventRecord, CephFsJournalEventSpanRecord, CephFsJournalMapProvenanceRecord,
    CephFsJournalReplayManifest, CephFsJournalReplayProjection, CephFsJournalRepo,
    CephFsJournalRepoError, CephFsJournalRepoResult, CephFsJournalWriteOutcome,
    CEPHFS_JOURNAL_DECODER_PROFILE, CEPHFS_JOURNAL_SCHEMA_VERSION,
};
pub use ceph_fs_metadata_inventory_repo::{
    cephfs_metadata_inventory_sha256, validate_cephfs_metadata_inventory, CephFsMetadataInventory,
    CephFsMetadataInventoryManifest, CephFsMetadataInventoryRepo, CephFsMetadataInventoryRepoError,
    CephFsMetadataInventoryRepoResult, CephFsMetadataObjectProjection, CephFsMetadataWriteOutcome,
    CEPHFS_METADATA_CLASSIFIER_PROFILE, CEPHFS_METADATA_SCHEMA_VERSION,
};
pub use ceph_fs_namespace_assembly_repo::{
    CephFsNamespaceAssemblyRecord, CephFsNamespaceAssemblyRepo,
};
pub use ceph_fs_namespace_repo::{
    cephfs_namespace_projection_digest, cephfs_namespace_projection_sha256, CephFsDentryRecord,
    CephFsFileCatalogSummary, CephFsFileLayoutRecord, CephFsFileLocatorRecord, CephFsInodeRecord,
    CephFsNamespaceDiagnosticRecord, CephFsNamespaceManifest, CephFsNamespaceProjection,
    CephFsNamespaceRepo, CephFsNamespaceRepoError, CephFsNamespaceRepoResult,
    CephFsNamespaceWriteOutcome, CephFsPublishedCatalog, CephFsSparseExtentRecord,
    CEPHFS_NAMESPACE_DECODER_PROFILE, CEPHFS_NAMESPACE_SCHEMA_VERSION,
};
pub use ceph_osd_device_binding_repo::{
    CephOsdDeviceBindingAggregate, CephOsdDeviceBindingRecord, CephOsdDeviceBindingRepo,
    CephOsdPvBindingRecord, CephOsdRegisteredSourceIdentity, CephOsdSourceBoundDevice,
};
pub use ceph_osd_repo::{
    CephOsdInventoryRecord, CephOsdLabelReplicaRecord, CephOsdRepo, CephRocksdbMetadataSnapshot,
};
pub use ceph_rocksdb_latest_state_repo::{
    validate_replacement as validate_rocksdb_latest_state_replacement,
    CephRocksdbLatestStateRecord, CephRocksdbLatestStateRepo,
};
pub use ceph_rocksdb_repo::{
    CephRocksdbAggregate, CephRocksdbColumnFamilyRecord, CephRocksdbLiveSstRecord,
    CephRocksdbManifestRecord, CephRocksdbRepo,
};
pub use ceph_rocksdb_sst_repo::{
    CephRocksdbSstRecord, CephRocksdbSstRepo, ROCKSDB_BLOCK_BASED_TABLE_MAGIC_HEX,
};
pub use ceph_rocksdb_wal_repo::{
    CephRocksdbWalAggregate, CephRocksdbWalFileRecord, CephRocksdbWalRecord, CephRocksdbWalRepo,
};
pub use cephfs_projection_ops::namespace_locator_payloads;
pub use content_index_repo::ContentIndexRepo;
pub use correlation_repo::{
    clear_correlation_cache, get_correlation_snapshot_cache, resolve_case_id,
    store_correlation_snapshot_cache, CachedSnapshotRow,
};
pub use datasource_repo::DataSourceRepo;
pub use deleted_recovery_repo::{
    DeletedRecoveryAggregate, DeletedRecoveryHashAlgorithm, DeletedRecoveryPageRecord,
    DeletedRecoveryRecord, DeletedRecoveryRepo, RecoveryIssueRecord, RecoveryRangeRecord,
    RecoveryScanRecord,
};
pub use file_repo::{
    file_entry, file_record, sort_entries, FileRepo, FileSortDirection, FileSortKey,
    MAX_FILE_QUERY_ROWS,
};
pub use filesystem_locator_repo::{
    FilesystemDirectoryLocatorRecord, FilesystemFileLocatorRecord, FilesystemLocatorRecord,
    FilesystemLocatorRepo,
};
pub use graph_repo::{
    Direction, FileTreeProjectionPage, FileTreeProjectionRecord, GraphNeighborPage,
    GraphNodePageCursor, GraphRepo, GraphSnapshot,
};
pub use infrastructure_network_fact_repo::{
    InfrastructureNetworkConfigRow, InfrastructureNetworkFactRepo,
};
pub use linux_evidence_facts_repo::LinuxEvidenceFactsRepo;
pub use observation_repo::{
    observation_detail_digest, read_observation_detail, write_observation_detail,
};
pub use physical_content_repo::{
    read_physical_content, read_physical_content_binding, write_physical_content,
    PhysicalContentRead,
};
pub use source_meta_repo::{
    SourceMetaRepo, ARTIFACT_CURSOR_REVISION_KEY, COLLECTION_MEMBER_VERIFICATION_KEY,
    SEARCH_INPUT_REVISION_KEY, TIMELINE_CURSOR_REVISION_KEY,
};
pub use systemd_unit_repo::{SystemdCatalogRow, SystemdUnitRepo};
pub use timeline_projection_ops::{
    begin_graph_cache, clear_timeline_graph, source_case_id, TimelineGraphCache,
};
pub use timeline_projection_repo::{
    TimelineProjectionMetaState, TimelineProjectionMetaStatus, TimelineProjectionRepo,
};
pub use timeline_repo::{timeline_record, TimelineCursorRow, TimelineRepo, TimelineSortKey};
