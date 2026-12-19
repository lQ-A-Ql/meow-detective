//! Named read-only LVM, mdraid, and Btrfs pool access.

pub use crate::btrfs_pool::{
    discover as discover_btrfs_pools, open_file as open_btrfs_pool_file,
    open_filesystem as open_btrfs_pool_filesystem, read_descriptor as read_btrfs_pool_descriptor,
    validate_inputs as validate_btrfs_pool_inputs,
    validate_registered as validate_registered_btrfs_pool,
    write_descriptor as write_btrfs_pool_descriptor, BtrfsPoolMember, BtrfsPoolPlan,
    BtrfsSourceError, ADAPTER_VERSION as BTRFS_POOL_ADAPTER_VERSION,
    POLICY_VERSION as BTRFS_POOL_POLICY_VERSION,
};
pub use crate::lvm::{
    clear_mapping_cache, discover_volumes_from_collection,
    discover_volumes_from_registered_sources, lvm_descriptor_path, lvm_native_version,
    lvm_reader_content_bytes, lvm_volume_fingerprint, mapping_discovery_count, open_lvm_filesystem,
    open_lvm_partition, open_lvm_reader, open_lvm_volume_reader, plan_lvm_range,
    probe_lvm_filesystems, read_lvm_descriptor, registered_source_id as lvm_registered_source_id,
    write_lvm_descriptor, LvmPlanError, LvmPoolRequestCache, LvmRangePlan, LvmRangePlanError,
    LvmRangeSource, LvmVolumePlan, LvmVolumeReader, LvmVolumeSourcePlan, PreparedLvmFilesystem,
    RegisteredPvInput, LVM_ADAPTER_VERSION, LVM_POLICY_VERSION,
};
pub use crate::mdraid::{
    discover_linux_evidence_set_mdraid, discover_linux_evidence_set_mdraid_with_cancel,
    discover_mdraid_from_collection, mdraid_array_fingerprint, mdraid_descriptor_path,
    mdraid_native_version, mdraid_reader_content_bytes, open_mdraid_reader,
    open_persisted_mdraid_reader, read_mdraid_descriptor,
    registered_source_id as mdraid_registered_source_id, write_mdraid_descriptor, MdRaidArrayPlan,
    MdRaidDiscoveryMember, MdRaidMemberOrigin, MdRaidMemberPlan, MdRaidPlanError,
    PreparedMdRaidFilesystem,
};

// Identity, discovery failures and volume mappings needed for intake and COW views.
pub use fs_btrfs::{BtrfsDeviceIdentity, BtrfsPoolError};
pub use fs_lvm::{
    mdraid::MdRaidError,
    read_plan::{NativeLvRange, NativeLvReadPlanLimits, NativeLvReadTarget},
    LvReader, LvmError, LvmPool, LvmPoolPlan, SegmentArea, SegmentType, VolumeGroup,
};
