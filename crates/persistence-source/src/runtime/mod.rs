//! Source storage runtime: shared Fjall source stores, artifact store handles,
//! and source-scoped projection helpers.

mod artifact_pages;
mod artifact_root;
mod bound;
mod catalog_browse;
mod catalog_identity;
mod connection;
mod extensions;
mod generation;
mod generation_pin;
mod open;
pub mod partition_marker;
mod read_metadata;
mod registry;
pub mod search_marker;
mod source_counts;
mod storage;
mod timeline_extensions;
mod timeline_gate;
mod timeline_pages;

pub use bound::{open_source_for_build, open_source_read_only_from_source_db_path};
pub use connection::{open_store, open_store_for_write, require_source_store};
pub use generation::{open_source_generation_read_only, require_source_generation_store};
pub use generation_pin::{pin_source_generation, SourceGenerationPin};
pub(crate) use generation_pin::{pinned_generation, PinnedGeneration};
use std::path::{Path, PathBuf};
pub use timeline_gate::require_timeline_projection_complete;

pub use registry::{
    close_case_source_stores, close_source_store, close_source_store_at_path, SourceStoreCloseGuard,
};
pub use storage::{
    CaseStorageHandle, ReadOnly, ReadOnlyCaseStorageHandle, ReadOnlySourceStorageHandle,
    ReadOnlyStorageRuntime, ReadWrite, ReadWriteCaseStorageHandle, ReadWriteSourceStorageHandle,
    ReadWriteStorageRuntime, SourceStorageHandle, StorageRuntime, StorageRuntimeError,
};

pub fn source_storage_root(
    case_root: impl AsRef<Path>,
    source_id: &str,
) -> Result<PathBuf, StorageRuntimeError> {
    registry::source_storage_root(case_root.as_ref(), source_id)
}

pub fn open_source_read_only(
    case_root: impl AsRef<Path>,
    source_id: &str,
) -> Result<ReadOnlySourceStorageHandle, StorageRuntimeError> {
    let (_control, source_root) = registry::open_source_control(case_root.as_ref(), source_id)?;
    Ok(ReadOnlyStorageRuntime::open(source_root)?.source())
}

pub fn open_source_read_write(
    case_root: impl AsRef<Path>,
    source_id: &str,
) -> Result<ReadWriteSourceStorageHandle, StorageRuntimeError> {
    let (_control, source_root) = registry::open_source_control(case_root.as_ref(), source_id)?;
    Ok(ReadWriteStorageRuntime::open(source_root)?.source())
}

pub fn open_source_read_write_at_path(
    source_root: impl AsRef<Path>,
) -> Result<ReadWriteSourceStorageHandle, StorageRuntimeError> {
    Ok(ReadWriteStorageRuntime::open(source_root)?.source())
}

pub fn open_source_store_at_path(
    source_root: impl AsRef<Path>,
) -> Result<std::sync::Arc<persistence_fjall::SourceStore>, StorageRuntimeError> {
    registry::open_shared_source_store(
        source_root.as_ref(),
        persistence_fjall::DatabaseConfig::default(),
    )
}
