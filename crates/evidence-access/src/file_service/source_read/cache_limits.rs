use source_kernel::resource_budget::{Resources, MIB};

pub(crate) const MAX_SOURCE_DESCRIPTOR_CACHE_ENTRIES: usize = 4_096;
pub(crate) const MAX_SOURCE_PARTITION_CACHE_ENTRIES: usize = 64;
pub(crate) const MAX_CEPHFS_PREPARED_READERS: usize = 8;
pub(crate) const MAX_RESOLVED_PATH_CACHE_ENTRIES: usize = 4_096;
pub(crate) const MAX_NATIVE_FILESYSTEM_CACHE_ENTRIES: usize = 4;
pub(crate) const MAX_BOUND_HEADER_DESCRIPTOR_CACHE_ENTRIES: usize = 4_096;

const DESCRIPTOR_ENTRY_BYTES: u64 = 8 * 1024;
const PARTITION_ENTRY_BYTES: u64 = 4 * 1024;
const RESOLVED_PATH_ENTRY_BYTES: u64 = 256;
const NATIVE_FILESYSTEM_BYTES: u64 = 2 * MIB;

pub(crate) fn reservation() -> Resources {
    Resources {
        bytes: MAX_SOURCE_DESCRIPTOR_CACHE_ENTRIES as u64 * DESCRIPTOR_ENTRY_BYTES
            + MAX_SOURCE_PARTITION_CACHE_ENTRIES as u64 * PARTITION_ENTRY_BYTES
            + MAX_RESOLVED_PATH_CACHE_ENTRIES as u64 * RESOLVED_PATH_ENTRY_BYTES
            + MAX_NATIVE_FILESYSTEM_CACHE_ENTRIES as u64 * NATIVE_FILESYSTEM_BYTES,
        handles: (MAX_CEPHFS_PREPARED_READERS + MAX_NATIVE_FILESYSTEM_CACHE_ENTRIES + 2) as u64,
        ..Default::default()
    }
}
