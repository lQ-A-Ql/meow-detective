use super::{bounded_cache::BoundedCache, cache_limits};
use std::sync::Arc;

use evidence_core::FileSystemReader;

use ::ceph_reconstruction::ceph_reconstruction::DerivedRbdRuntime;

use crate::file_service::{
    derived_filesystem::open_derived_filesystem_with_scratch,
    filesystem_locators::{
        derived_filesystem_locator_scope, persist_filesystem_locators, restore_filesystem_locators,
        RestoredFilesystemLocatorCounts,
    },
    viewer::{
        descriptor_image_path_candidates, exact_partition_candidate, PreviewDescriptor,
        PreviewPartitionCandidate,
    },
    FileServiceError,
};

#[derive(Debug, Clone)]
struct ResolvedFilePath {
    filesystem_key: String,
    path: String,
}

impl super::cache_weight::CacheWeight for ResolvedFilePath {
    fn heap_bytes(&self) -> usize {
        self.filesystem_key.capacity() + self.path.capacity()
    }
}

pub(super) struct DerivedSourceReadCache {
    filesystems: BoundedCache<String, Box<dyn FileSystemReader + Send>>,
    filesystem_candidates: BoundedCache<String, PreviewPartitionCandidate>,
    filesystem_locator_scopes: BoundedCache<String, String>,
    persisted_locator_counts: BoundedCache<String, RestoredFilesystemLocatorCounts>,
    resolved_paths: BoundedCache<String, ResolvedFilePath>,
    filesystem_open_operations: u64,
}

impl Default for DerivedSourceReadCache {
    fn default() -> Self {
        Self {
            filesystems: BoundedCache::new(
                cache_limits::MAX_NATIVE_FILESYSTEM_CACHE_ENTRIES,
                cache_limits::FILESYSTEM_CACHE_BYTES,
            ),
            filesystem_candidates: BoundedCache::new(
                cache_limits::MAX_SOURCE_PARTITION_CACHE_ENTRIES,
                cache_limits::PARTITION_CACHE_BYTES,
            ),
            filesystem_locator_scopes: BoundedCache::new(
                cache_limits::MAX_SOURCE_PARTITION_CACHE_ENTRIES,
                cache_limits::LOCATOR_SCOPE_CACHE_BYTES,
            ),
            persisted_locator_counts: BoundedCache::new(
                cache_limits::MAX_SOURCE_PARTITION_CACHE_ENTRIES,
                cache_limits::LOCATOR_SCOPE_CACHE_BYTES,
            ),
            resolved_paths: BoundedCache::new(
                cache_limits::MAX_RESOLVED_PATH_CACHE_ENTRIES,
                cache_limits::RESOLVED_PATH_CACHE_BYTES,
            ),
            filesystem_open_operations: 0,
        }
    }
}

impl DerivedSourceReadCache {
    pub(super) fn read_file_header(
        &mut self,
        source_conn: &(impl persistence_source::SourceReadAccess + ?Sized),
        data_source_id: &domain::DataSourceId,
        runtime: &Arc<DerivedRbdRuntime>,
        descriptor: &PreviewDescriptor,
        max_bytes: usize,
        xfs_scratch: Option<crate::file_service::XfsScratchAllowance>,
    ) -> Result<Vec<u8>, FileServiceError> {
        let bounded = max_bytes.min(usize::try_from(descriptor.size).unwrap_or(usize::MAX));
        let mut bytes =
            Vec::with_capacity(bounded.min(infrastructure::constants::MAX_RANGE_LENGTH));
        let mut offset = 0u64;
        let mut xfs_scratch = xfs_scratch;
        while bytes.len() < bounded {
            let length = (bounded - bytes.len()).min(infrastructure::constants::MAX_RANGE_LENGTH);
            let chunk = self.read_file_range(
                source_conn,
                data_source_id,
                runtime,
                descriptor,
                offset,
                length,
                xfs_scratch.take(),
            )?;
            if chunk.is_empty() {
                break;
            }
            let short_read = chunk.len() < length;
            offset = offset.saturating_add(chunk.len() as u64);
            bytes.extend_from_slice(&chunk);
            if short_read {
                break;
            }
        }
        Ok(bytes)
    }

    #[allow(clippy::too_many_arguments)]
    fn read_file_range(
        &mut self,
        source_conn: &(impl persistence_source::SourceReadAccess + ?Sized),
        data_source_id: &domain::DataSourceId,
        runtime: &Arc<DerivedRbdRuntime>,
        descriptor: &PreviewDescriptor,
        offset: u64,
        length: usize,
        xfs_scratch: Option<crate::file_service::XfsScratchAllowance>,
    ) -> Result<Vec<u8>, FileServiceError> {
        runtime.validate()?;
        let bytes = self.read_file_range_inner(
            source_conn,
            data_source_id,
            runtime,
            descriptor,
            offset,
            length,
            xfs_scratch,
        )?;
        runtime.validate()?;
        Ok(bytes)
    }

    #[allow(clippy::too_many_arguments)]
    fn read_file_range_inner(
        &mut self,
        source_conn: &(impl persistence_source::SourceReadAccess + ?Sized),
        data_source_id: &domain::DataSourceId,
        runtime: &Arc<DerivedRbdRuntime>,
        descriptor: &PreviewDescriptor,
        offset: u64,
        length: usize,
        xfs_scratch: Option<crate::file_service::XfsScratchAllowance>,
    ) -> Result<Vec<u8>, FileServiceError> {
        if let Some(resolved) = self.resolved_paths.get(&descriptor.file_id).cloned() {
            if let Some(filesystem) = self.filesystems.get(&resolved.filesystem_key) {
                match filesystem.read_file_range(&resolved.path, offset, length) {
                    Ok(bytes) => return Ok(bytes),
                    Err(error) if path_miss(&error) => tracing::debug!(
                        file_id = %descriptor.file_id,
                        path = %resolved.path,
                        error = %error,
                        "Cached derived-source path failed; resolving again"
                    ),
                    Err(error) => return Err(error.into()),
                }
            }
            self.resolved_paths.remove(&descriptor.file_id);
        }

        let paths = descriptor_image_path_candidates(descriptor);
        let candidate = exact_partition_candidate(descriptor)?;
        let key = filesystem_key(candidate)?;
        if !self.filesystems.contains_key(&key) {
            let filesystem = open_derived_filesystem_with_scratch(runtime, candidate, xfs_scratch)?;
            let catalog_fingerprint =
                source_kernel::storage::catalog_fingerprint(runtime.lineage_fingerprint());
            let locator_scope = derived_filesystem_locator_scope(&catalog_fingerprint, candidate)?;
            let persisted_counts = restore_filesystem_locators(
                source_conn,
                data_source_id,
                candidate,
                &locator_scope,
                filesystem.as_ref(),
            );
            self.persisted_locator_counts
                .insert(key.clone(), persisted_counts);
            self.filesystem_candidates
                .insert(key.clone(), candidate.clone());
            self.filesystem_locator_scopes
                .insert(key.clone(), locator_scope);
            self.filesystems.insert(key.clone(), filesystem);
            self.filesystem_open_operations = self.filesystem_open_operations.saturating_add(1);
        }
        if let Some(filesystem) = self.filesystems.get(&key) {
            for path in &paths {
                match filesystem.read_file_range(path, offset, length) {
                    Ok(bytes) => {
                        self.cache_resolved_path(
                            descriptor.file_id.clone(),
                            ResolvedFilePath {
                                filesystem_key: key.clone(),
                                path: path.clone(),
                            },
                        );
                        return Ok(bytes);
                    }
                    Err(error) if path_miss(&error) => {}
                    Err(error) => return Err(error.into()),
                }
            }
        }

        Err(FileServiceError::not_found(format!(
            "Ceph RBD file '{}' could not be resolved in the prepared source",
            descriptor.path
        )))
    }

    pub(super) fn flush_filesystem_locators(
        &mut self,
        source_conn: &(impl persistence_source::SourceWriteAccess + ?Sized),
        data_source_id: &domain::DataSourceId,
    ) -> Result<(), FileServiceError> {
        for (key, filesystem) in self.filesystems.iter() {
            let current_counts = RestoredFilesystemLocatorCounts {
                directories: filesystem.directory_locators().len(),
                files: filesystem.file_locators().len(),
            };
            let persisted_counts = self
                .persisted_locator_counts
                .get(key)
                .copied()
                .unwrap_or_default();
            if current_counts.directories <= persisted_counts.directories
                && current_counts.files <= persisted_counts.files
            {
                continue;
            }
            let Some(candidate) = self.filesystem_candidates.get(key) else {
                continue;
            };
            let Some(locator_scope) = self.filesystem_locator_scopes.get(key) else {
                return Err(FileServiceError::other(
                    "Derived filesystem locator scope is missing",
                ));
            };
            persist_filesystem_locators(
                source_conn,
                data_source_id,
                candidate,
                locator_scope,
                filesystem.as_ref(),
            )?;
            self.persisted_locator_counts
                .insert(key.clone(), current_counts);
        }
        Ok(())
    }

    pub(super) fn filesystem_read_metrics(&self) -> evidence_core::FileSystemReadMetrics {
        let mut total = evidence_core::FileSystemReadMetrics {
            filesystem_open_operations: self.filesystem_open_operations,
            ..evidence_core::FileSystemReadMetrics::default()
        };
        for filesystem in self.filesystems.values() {
            total.merge(filesystem.read_metrics());
        }
        total
    }

    fn cache_resolved_path(&mut self, file_id: String, resolved: ResolvedFilePath) {
        self.resolved_paths.insert(file_id, resolved);
    }
}

fn path_miss(error: &std::io::Error) -> bool {
    matches!(
        error.kind(),
        std::io::ErrorKind::NotFound
            | std::io::ErrorKind::NotADirectory
            | std::io::ErrorKind::IsADirectory
    )
}

fn filesystem_key(candidate: &PreviewPartitionCandidate) -> Result<String, FileServiceError> {
    serde_json::to_string(candidate).map_err(|error| {
        FileServiceError::other(format!(
            "Ceph RBD partition identity could not be serialized: {error}"
        ))
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/file_service/source_read/derived_cache.rs"]
mod tests;
