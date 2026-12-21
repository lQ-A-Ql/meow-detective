use super::{artifact_root, registry, StorageRuntimeError};
use artifact_storage::ArtifactStore;
use persistence_fjall::{DatabaseConfig, FjallStorageError, SourceStore};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

#[derive(Clone)]
pub(super) struct OpenParts {
    pub(super) source_root: PathBuf,
    pub(super) source_store: Arc<SourceStore>,
    pub(super) artifact_store: Arc<ArtifactStore>,
}

const MAX_REQUEST_SOURCES: usize = 8;

thread_local! {
    static REQUEST: std::cell::RefCell<Option<Vec<OpenParts>>> = const { std::cell::RefCell::new(None) };
}

/// Share the already opened read capability during a synchronous request.
/// Source routing and generation checks still run at every acquisition.
pub fn with_read_request<T>(read: impl FnOnce() -> T) -> T {
    struct Guard(Option<Vec<OpenParts>>);
    impl Drop for Guard {
        fn drop(&mut self) {
            drop(REQUEST.replace(self.0.take()));
        }
    }
    let _guard = Guard(REQUEST.replace(Some(Vec::new())));
    read()
}

pub(super) fn open_parts(
    source_root: &Path,
    read_only: bool,
    config: DatabaseConfig,
) -> Result<OpenParts, StorageRuntimeError> {
    let started = std::time::Instant::now();
    if read_only {
        if !source_root.exists() {
            return Err(StorageRuntimeError::MissingRoot(source_root.to_path_buf()));
        }
        if !source_root.is_dir() {
            return Err(StorageRuntimeError::InvalidRoot(source_root.to_path_buf()));
        }
        if !source_root.join("version").is_file() {
            return Err(StorageRuntimeError::MissingRoot(source_root.to_path_buf()));
        }
    } else {
        std::fs::create_dir_all(source_root)
            .map_err(|error| StorageRuntimeError::Source(FjallStorageError::Io(error)))?;
    }
    let source_store = registry::open_store(source_root, config)?;
    if read_only {
        if let Some(parts) = REQUEST.with_borrow_mut(|slot| {
            let entries = slot.as_mut()?;
            let index = entries.iter().position(|parts| {
                parts.source_root == source_root && Arc::ptr_eq(&parts.source_store, &source_store)
            })?;
            entries[index..].rotate_left(1);
            entries.last().cloned()
        }) {
            return Ok(parts);
        }
    }
    let artifact_root = artifact_root::artifact_objects_root(source_root);
    let artifact_store = Arc::new(if read_only {
        ArtifactStore::from_existing_objects_root(&artifact_root)?
    } else {
        ArtifactStore::from_objects_root(&artifact_root)?
    });
    persistence_fjall::instrumentation::record_source_session_open();
    tracing::debug!(
        source_root = %source_root.display(),
        read_only,
        elapsed_ms = started.elapsed().as_millis(),
        "Fjall source storage opened"
    );
    let parts = OpenParts {
        source_root: source_root.to_path_buf(),
        source_store,
        artifact_store,
    };
    if read_only {
        REQUEST.with_borrow_mut(|slot| {
            if let Some(entries) = slot {
                if entries.len() == MAX_REQUEST_SOURCES {
                    entries.remove(0);
                }
                entries.push(parts.clone());
            }
        });
    }
    Ok(parts)
}
