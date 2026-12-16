//! Business-neutral partition and filesystem probe model.
//!
//! The probe reads on-disk metadata only: it never mounts, never writes, and
//! never resolves application-level data-source state. Application services
//! re-export these items so existing `crate::datasource_service::*` paths stay
//! stable.

pub(crate) mod bluestore;
pub(crate) mod direct_ntfs_volume;
pub(crate) mod fs_magic;
pub(crate) mod partition_index;
pub(crate) mod probe;
pub(crate) mod tables;
pub(crate) mod types;

pub use bluestore::{has_bluestore_label, has_bluestore_label_at};
pub use direct_ntfs_volume::probe as probe_direct_ntfs_volume;
pub use fs_magic::{
    detect_boot_filesystem, is_exfat_boot_sector, kind_label, read_boot_filesystem, read_iso9660,
    read_sector, SECTOR_SIZE,
};
pub use partition_index::{assign_effective_partition_indices, effective_partition_index};
pub use probe::identity::read_filesystem_uuid;
pub use probe::{
    detect_image_filesystem, detect_image_filesystem_from_tables, partition_display_name,
    volume_display_name,
};
pub use tables::PartitionTables;
pub use types::{
    DataSourceError, ImageFilesystemCandidate, ImageFilesystemKind, ImageFilesystemProbe,
    ImageFilesystemSource, LvmDiscoverySource, LvmLogicalVolumeIdentity, LvmPhysicalVolumeSource,
    PartitionRecord, PartitionStatus, Result, UnsupportedImageKind, UnsupportedImageVolume,
};

#[cfg(test)]
#[path = "../../tests/unit/partition_probe.rs"]
mod tests;
