//! Data-source attachment, partition queries, and source catalog projection.
//!
//! Partition probe items are selected from `image_access::partition_probe`.
//! Probe `PartitionRecord` and persisted `StoredPartitionRecord` remain distinct.

use domain::DataSourceKind;
use std::path::Path;

mod attach;
mod lvm;

pub use crate::catalog_projection::{
    mark_catalog_projection_seeded, mirror_catalog_records_from_connection_with_control,
    CatalogProjectionError,
};
pub use crate::partition_capabilities::is_bitlocker_partition;
pub use crate::partition_query_service::{
    PartitionQueryRepo, PartitionRecord as StoredPartitionRecord,
};
pub use crate::partition_storage_service::{
    partition_projection_marker, replace_from_probe as replace_partitions_from_probe,
    PartitionStorageError,
};
pub use attach::{attach_data_source, attach_data_source_with_storage, classify_data_source_path};
pub use image_access::partition_probe::{
    assign_effective_partition_indices, detect_image_filesystem,
    detect_image_filesystem_from_tables, effective_partition_index, has_bluestore_label,
    is_exfat_boot_sector, kind_label as fs_magic_kind_label, partition_display_name,
    probe_direct_ntfs_volume, read_boot_filesystem, read_filesystem_uuid, volume_display_name,
    DataSourceError, ImageFilesystemCandidate, ImageFilesystemKind, ImageFilesystemProbe,
    ImageFilesystemSource, LvmDiscoverySource, LvmLogicalVolumeIdentity, LvmPhysicalVolumeSource,
    PartitionRecord, PartitionStatus, PartitionTables, Result, UnsupportedImageKind,
    UnsupportedImageVolume,
};
pub fn list_local_disks() -> Result<Vec<evidence_core::LocalDiskInfo>> {
    evidence_core::list_local_disks().map_err(DataSourceError::Io)
}
pub use lvm::expand_lvm_pool_candidates;
pub use lvm::{lvm_source_fingerprint, normalize_lvm_uuid_for_match};
pub use lvm::{CollectionPlanError, ImageCollectionCatalogSnapshot, ImageCollectionPlan};
pub use lvm::{FrozenCollectionSource, NativeCollectionProbe, ProbedCollectionSource};

pub fn open_evidence_reader(
    source_path: &Path,
    source_kind: &DataSourceKind,
) -> std::io::Result<Box<dyn evidence_core::EvidenceReader>> {
    crate::source_runtime::open_factory(source_path, source_kind)?.open_reader()
}

#[cfg(test)]
#[path = "../tests/unit/datasource_service.rs"]
mod tests;

pub use crate::catalog_build::admission::{catalog_reader_floor, prepare_readers, CatalogReaders};
pub use crate::catalog_build::{
    build_and_publish, enumerate_block_catalog, enumerate_partition, format_partition_root_name,
    CatalogRequest, FilesystemFactory,
};
pub use crate::import_precheck::{
    prepare_import_source_config, prepare_import_source_config_from_path,
    prepare_import_source_config_from_path_with_kind, prepare_import_source_config_with_kind,
    ImportSetMemberConfig, ImportSourceConfig, ImportSourceConfigError, ImportSourceMode,
};
