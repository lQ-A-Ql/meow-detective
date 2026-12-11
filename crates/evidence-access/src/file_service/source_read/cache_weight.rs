use std::mem::size_of;

use serde_json::Value;

use super::cache_limits::READER_RETAINED_BYTES;
use crate::file_service::{
    filesystem_locators::RestoredFilesystemLocatorCounts, viewer::PreviewPartitionCandidate,
};

pub(crate) trait CacheWeight {
    fn heap_bytes(&self) -> usize;
}

impl CacheWeight for String {
    fn heap_bytes(&self) -> usize {
        self.capacity()
    }
}

impl CacheWeight for usize {
    fn heap_bytes(&self) -> usize {
        0
    }
}

impl CacheWeight for Value {
    fn heap_bytes(&self) -> usize {
        match self {
            Self::String(value) => value.capacity(),
            Self::Array(values) => values.heap_bytes(),
            Self::Object(values) => values
                .iter()
                .map(|(key, value)| {
                    size_of::<(String, Value)>()
                        + 4 * size_of::<usize>()
                        + key.capacity()
                        + value.heap_bytes()
                })
                .sum(),
            _ => 0,
        }
    }
}

impl<T: CacheWeight> CacheWeight for Vec<T> {
    fn heap_bytes(&self) -> usize {
        self.capacity() * size_of::<T>() + self.iter().map(T::heap_bytes).sum::<usize>()
    }
}

impl CacheWeight for PreviewPartitionCandidate {
    fn heap_bytes(&self) -> usize {
        self.lvm_identity.as_ref().map_or(0, |identity| {
            identity.vg_uuid.capacity()
                + identity.vg_name.capacity()
                + identity.lv_uuid.capacity()
                + identity.lv_name.capacity()
                + identity.pv_offsets.capacity() * size_of::<u64>()
                + identity.pv_sources.capacity()
                    * size_of::<source_kernel::partition_probe::LvmPhysicalVolumeSource>()
                + identity
                    .pv_sources
                    .iter()
                    .map(|source| {
                        source.source_path.capacity()
                            + source.pv_uuid.capacity()
                            + source.pv_name.as_ref().map_or(0, String::capacity)
                    })
                    .sum::<usize>()
        })
    }
}

impl CacheWeight for RestoredFilesystemLocatorCounts {
    fn heap_bytes(&self) -> usize {
        0
    }
}

impl CacheWeight for Box<dyn evidence_core::FileSystemReader + Send> {
    fn heap_bytes(&self) -> usize {
        READER_RETAINED_BYTES
    }
}

impl CacheWeight for ceph_reconstruction::ceph_reconstruction::PreparedCephFsFileReader {
    fn heap_bytes(&self) -> usize {
        READER_RETAINED_BYTES
    }
}
