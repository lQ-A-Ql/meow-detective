use std::{collections::HashMap, path::Path, sync::Arc};

use domain::{CaseId, DataSourceId, FileEntryId};
use persistence_source::repositories::file_repo::FileRepo;
use serde_json::Value;

use ::ceph_reconstruction::ceph_reconstruction::{
    build_derived_rbd_runtime, open_cephfs_file_reader, DerivedRbdRuntime, PreparedCephFsFileReader,
};

use crate::file_service::{
    viewer::{
        descriptor_for_file_with_cache, open_host_evidence_reader,
        read_file_header_for_descriptor_with_context, read_file_header_with_context,
        PreviewDescriptor, PreviewReadContext,
    },
    FileServiceError,
};
mod bitlocker;
mod cache;
mod context;
mod derived_cache;
mod hint;
mod metadata;
mod native_cache;
mod parallel;
mod prepared;
mod prepared_lvm;
mod preview_context;
mod scope;
mod stream;

use cache::{cache_partition_candidates, cache_preview_descriptor};
use derived_cache::DerivedSourceReadCache;
pub use parallel::ParallelSourceReaders;
pub use stream::SourceExtractionMode;

pub(crate) const MAX_SOURCE_DESCRIPTOR_CACHE_ENTRIES: usize = 4_096;
const MAX_SOURCE_PARTITION_CACHE_ENTRIES: usize = 64;
const MAX_CEPHFS_PREPARED_READERS: usize = 8;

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
    source_conn: &'a rusqlite::Connection,
    case_conn: &'a rusqlite::Connection,
    case_root: &'a Path,
    case_id: &'a CaseId,
    data_source_id: &'a DataSourceId,
    descriptors: HashMap<String, Value>,
    source_location: Option<(String, String)>,
    partition_candidates:
        HashMap<usize, Vec<crate::file_service::viewer::PreviewPartitionCandidate>>,
    derived_runtime: Option<Arc<DerivedRbdRuntime>>,
    derived_reads: DerivedSourceReadCache,
    native_filesystems: HashMap<String, Box<dyn evidence_core::FileSystemReader + Send>>,
    cephfs_readers: HashMap<String, PreparedCephFsFileReader>,
    bitlocker_runtime: Option<Arc<crate::bitlocker_runtime::BitLockerUnlockRegistry>>,
    read_scope: Option<source_kernel::source_runtime::read_scope::SourceReadScope>,
    prepared_lvm: Option<Arc<crate::lvm::PreparedLvmFilesystem>>,
}

/// Per-worker state for reading a derived source through one shared runtime.
///
/// The state owns only descriptor metadata. Expensive RBD provider, evidence
/// reader, plan-cache, and verified-page state stay shared in `derived_runtime`.
pub struct PreparedSourceReadState {
    case_id: String,
    data_source_id: DataSourceId,
    descriptors: HashMap<String, Value>,
    derived_runtime: Arc<DerivedRbdRuntime>,
    derived_reads: DerivedSourceReadCache,
}

#[cfg(test)]
#[path = "../../tests/unit/file_service/source_read.rs"]
mod tests;
