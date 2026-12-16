//! Data-source attachment, LVM expansion, and the partition-probe facade.
//!
//! The partition probe model lives in `source-kernel::partition_probe` so the
//! lower storage kernel can detect filesystems without depending on this
//! application-service crate. The re-exports below keep the historical
//! `crate::datasource_service::*` paths stable.

mod attach;
mod lvm;
mod reader;

pub use attach::{attach_data_source, attach_data_source_with_storage, classify_data_source_path};
pub use source_kernel::partition_probe::has_bluestore_label;
pub use source_kernel::partition_probe::is_exfat_boot_sector;
pub use source_kernel::partition_probe::read_boot_filesystem;
pub fn list_local_disks() -> Result<Vec<evidence_core::LocalDiskInfo>> {
    evidence_core::list_local_disks().map_err(DataSourceError::Io)
}
pub use lvm::expand_lvm_pool_candidates;
pub use lvm::{lvm_source_fingerprint, normalize_lvm_uuid_for_match};
pub use lvm::{CollectionPlanError, ImageCollectionCatalogSnapshot, ImageCollectionPlan};
pub use lvm::{FrozenCollectionSource, NativeCollectionProbe};
pub use reader::open_evidence_reader;
pub use source_kernel::partition_probe::assign_effective_partition_indices;
pub use source_kernel::partition_probe::detect_image_filesystem;
pub use source_kernel::partition_probe::effective_partition_index;
pub use source_kernel::partition_probe::partition_display_name;
pub use source_kernel::partition_probe::read_filesystem_uuid;
pub use source_kernel::partition_probe::volume_display_name;
pub use source_kernel::partition_probe::DataSourceError;
pub use source_kernel::partition_probe::ImageFilesystemCandidate;
pub use source_kernel::partition_probe::ImageFilesystemKind;
pub use source_kernel::partition_probe::ImageFilesystemProbe;
pub use source_kernel::partition_probe::ImageFilesystemSource;
pub use source_kernel::partition_probe::LvmDiscoverySource;
pub use source_kernel::partition_probe::LvmLogicalVolumeIdentity;
pub use source_kernel::partition_probe::LvmPhysicalVolumeSource;
pub use source_kernel::partition_probe::PartitionRecord;
pub use source_kernel::partition_probe::PartitionStatus;
pub use source_kernel::partition_probe::Result;
pub use source_kernel::partition_probe::UnsupportedImageKind;
pub use source_kernel::partition_probe::UnsupportedImageVolume;
pub use source_kernel::partition_probe::{
    kind_label as fs_magic_kind_label, probe_direct_ntfs_volume,
};

#[cfg(test)]
#[path = "../tests/unit/datasource_service.rs"]
mod tests;
