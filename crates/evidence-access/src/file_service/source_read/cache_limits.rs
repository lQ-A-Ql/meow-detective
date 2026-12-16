use source_kernel::resources::Resources;
use source_kernel::resources::MIB;

pub(crate) const MAX_SOURCE_DESCRIPTOR_CACHE_ENTRIES: usize = 4_096;
pub(crate) const MAX_SOURCE_PARTITION_CACHE_ENTRIES: usize = 64;
pub(crate) const MAX_CEPHFS_PREPARED_READERS: usize = 8;
pub(crate) const MAX_RESOLVED_PATH_CACHE_ENTRIES: usize = 4_096;
pub(crate) const MAX_NATIVE_FILESYSTEM_CACHE_ENTRIES: usize = 4;
pub(crate) const MAX_BOUND_HEADER_DESCRIPTOR_CACHE_ENTRIES: usize = 4_096;

pub(crate) const DESCRIPTOR_CACHE_BYTES: usize = 32 * MIB as usize;
pub(crate) const PARTITION_CACHE_BYTES: usize = 256 * 1024;
pub(crate) const RESOLVED_PATH_CACHE_BYTES: usize = MIB as usize;
pub(crate) const LOCATOR_SCOPE_CACHE_BYTES: usize = 64 * 1024;
// Opaque filesystem and CephFS reader state uses the session's resource estimate.
pub(crate) const READER_RETAINED_BYTES: usize = 2 * MIB as usize;
pub(crate) const FILESYSTEM_CACHE_BYTES: usize =
    MAX_NATIVE_FILESYSTEM_CACHE_ENTRIES * (READER_RETAINED_BYTES + 8 * 1024);
pub(crate) const CEPHFS_CACHE_BYTES: usize =
    MAX_CEPHFS_PREPARED_READERS * (READER_RETAINED_BYTES + 8 * 1024);

pub(crate) fn reservation() -> Resources {
    Resources {
        bytes: (DESCRIPTOR_CACHE_BYTES
            + PARTITION_CACHE_BYTES * 2
            + RESOLVED_PATH_CACHE_BYTES
            + FILESYSTEM_CACHE_BYTES * 2
            + CEPHFS_CACHE_BYTES
            + LOCATOR_SCOPE_CACHE_BYTES * 2) as u64,
        handles: (MAX_CEPHFS_PREPARED_READERS + MAX_NATIVE_FILESYSTEM_CACHE_ENTRIES * 2 + 2) as u64,
        ..Default::default()
    }
}
