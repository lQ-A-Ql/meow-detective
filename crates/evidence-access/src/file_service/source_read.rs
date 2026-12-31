use std::{path::Path, sync::Arc};

use domain::{CaseId, DataSourceId, FileEntryId};
use persistence_source::repositories::FileRepo;
use serde_json::Value;

use crate::ceph::{build_derived_rbd_runtime_bound, open_cephfs_file_reader, DerivedRbdRuntime};
use ceph_reconstruction::ceph_reconstruction::PreparedCephFsFileReader;

use crate::file_service::{
    viewer::{
        descriptor_for_file_with_cache, open_host_evidence_reader,
        read_file_header_for_descriptor_with_context, read_file_header_with_context,
        PreviewDescriptor, PreviewReadContext,
    },
    FileServiceError,
};
mod bitlocker;
pub(super) mod bounded_cache;
mod cache;
pub(super) mod cache_limits;
mod cache_weight;
mod context;
mod derived_cache;
mod hint;
mod metadata;
mod native_cache;
mod parallel;
mod prepared_lvm;
mod preview_context;
mod runtime;
mod scope;
mod session;
mod stream;

use bounded_cache::BoundedCache;
use cache::{cache_partition_candidates, cache_preview_descriptor};
pub(crate) use cache_limits::MAX_SOURCE_DESCRIPTOR_CACHE_ENTRIES;
pub(crate) use cache_limits::MAX_SOURCE_PARTITION_CACHE_ENTRIES;
use derived_cache::DerivedSourceReadCache;
pub use parallel::ParallelSourceReaders;
pub use session::SourceReadSession;
pub use stream::SourceExtractionMode;

pub fn source_read_session_reservation() -> source_kernel::resources::Resources {
    cache_limits::reservation()
}

#[derive(Debug, Clone)]
pub struct SourceReadFileHint {
    file_id: FileEntryId,
    data_source_id: DataSourceId,
    partition_index: Option<usize>,
    path: String,
    size: u64,
    encrypted: bool,
}

/// Source-bound evidence reader shared by preview, analysis, and reporting.
///
/// The context binds a source database to its case registration and keeps a
/// single derived RBD runtime alive for the duration of the caller's use case.
pub struct SourceReadContext<'a> {
    source_conn: persistence_source::SourceReadView<'a>,
    case_conn: persistence_sqlite::CaseReadView<'a>,
    case_root: &'a Path,
    case_id: CaseId,
    data_source_id: DataSourceId,
    read_scope: source_kernel::source_runtime::SourceReadScope,
    state: SourceReadState,
}

struct SourceReadState {
    descriptors: BoundedCache<String, Value>,
    source_location: Option<(String, String)>,
    partition_candidates:
        BoundedCache<usize, Vec<crate::file_service::viewer::PreviewPartitionCandidate>>,
    derived_runtime: Option<Arc<DerivedRbdRuntime>>,
    derived_reads: DerivedSourceReadCache,
    native_filesystems: BoundedCache<String, Box<dyn evidence_core::FileSystemReader + Send>>,
    cephfs_readers: BoundedCache<String, PreparedCephFsFileReader>,
    bitlocker_runtime: Option<Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>>,
    bounded_readers: bool,
    prepared_lvm: Option<Arc<crate::lvm::PreparedLvmFilesystem>>,
    prepared_lvm_partitions: Option<Vec<crate::file_service::viewer::PreviewPartitionCandidate>>,
    xfs_scratch: Option<crate::file_service::XfsScratchAllowance>,
}

impl Default for SourceReadState {
    fn default() -> Self {
        Self {
            descriptors: BoundedCache::new(
                MAX_SOURCE_DESCRIPTOR_CACHE_ENTRIES,
                cache_limits::DESCRIPTOR_CACHE_BYTES,
            ),
            source_location: None,
            partition_candidates: BoundedCache::new(
                MAX_SOURCE_PARTITION_CACHE_ENTRIES,
                cache_limits::PARTITION_CACHE_BYTES,
            ),
            derived_runtime: None,
            derived_reads: DerivedSourceReadCache::default(),
            native_filesystems: BoundedCache::new(
                cache_limits::MAX_NATIVE_FILESYSTEM_CACHE_ENTRIES,
                cache_limits::FILESYSTEM_CACHE_BYTES,
            ),
            cephfs_readers: BoundedCache::new(
                cache_limits::MAX_CEPHFS_PREPARED_READERS,
                cache_limits::CEPHFS_CACHE_BYTES,
            ),
            bitlocker_runtime: None,
            bounded_readers: false,
            prepared_lvm: None,
            prepared_lvm_partitions: None,
            xfs_scratch: None,
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/file_service/source_read.rs"]
mod tests;
