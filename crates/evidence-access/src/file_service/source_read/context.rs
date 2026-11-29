//! context support for source-bound reads.
use super::*;
impl<'a> SourceReadContext<'a> {
    pub fn new(
        source_conn: &'a rusqlite::Connection,
        case_conn: &'a rusqlite::Connection,
        case_root: &'a Path,
        case_id: &'a CaseId,
        data_source_id: &'a DataSourceId,
    ) -> Self {
        Self {
            source_conn,
            case_conn,
            case_root,
            case_id,
            data_source_id,
            descriptors: HashMap::new(),
            source_location: None,
            partition_candidates: HashMap::new(),
            derived_runtime: None,
            derived_reads: DerivedSourceReadCache::default(),
            native_filesystems: HashMap::new(),
            cephfs_readers: HashMap::new(),
            bitlocker_runtime: None,
            read_scope: None,
            prepared_lvm: None,
        }
    }

    pub fn source_connection(&self) -> &rusqlite::Connection {
        self.source_conn
    }

    pub fn read_file_header_by_id(
        &mut self,
        file_id: &FileEntryId,
        max_bytes: usize,
    ) -> Result<Vec<u8>, FileServiceError> {
        self.validate_scope()?;
        let bytes = self.read_file_header_inner(file_id, max_bytes)?;
        self.validate_scope()?;
        Ok(bytes)
    }

    fn read_file_header_inner(
        &mut self,
        file_id: &FileEntryId,
        max_bytes: usize,
    ) -> Result<Vec<u8>, FileServiceError> {
        self.validate_scope()?;
        let descriptor = descriptor_for_file_with_cache(&mut *self, file_id)?;
        if descriptor.source_kind == "ceph_rbd" {
            let runtime = self.derived_runtime()?.clone();
            return self.derived_reads.read_file_header(
                self.source_conn,
                self.data_source_id,
                &runtime,
                &descriptor,
                max_bytes,
            );
        }
        if let Some(bytes) = self.read_native_header(&descriptor, max_bytes)? {
            return Ok(bytes);
        }
        read_file_header_with_context(self, file_id, max_bytes)
    }

    pub fn read_file_header_with_metadata(
        &mut self,
        hint: SourceReadFileHint,
        max_bytes: usize,
    ) -> Result<Vec<u8>, FileServiceError> {
        if hint.data_source_id != *self.data_source_id {
            return Err(FileServiceError::security(
                "Source-read hint does not belong to the bound data source",
            ));
        }
        metadata::validate_hint_encryption(self.source_conn, &hint)?;
        self.validate_scope()?;
        let Some(partition_index) = hint.partition_index else {
            return self.read_file_header_by_id(&hint.file_id, max_bytes);
        };
        let (source_kind, source_path) = self.source_location()?.clone();
        let descriptor =
            self.descriptor_for_hint(&hint, partition_index, source_kind, source_path)?;
        if descriptor.source_kind != "ceph_rbd" {
            if let Some(bytes) = self.read_native_header(&descriptor, max_bytes)? {
                return Ok(bytes);
            }
            return read_file_header_for_descriptor_with_context(self, &descriptor, max_bytes);
        }
        let runtime = self.derived_runtime()?.clone();
        self.derived_reads.read_file_header(
            self.source_conn,
            self.data_source_id,
            &runtime,
            &descriptor,
            max_bytes,
        )
    }

    pub fn flush_derived_filesystem_locators(&mut self) -> Result<(), FileServiceError> {
        self.derived_reads
            .flush_filesystem_locators(self.source_conn, self.data_source_id)
    }

    pub fn filesystem_read_metrics(&self) -> evidence_core::FileSystemReadMetrics {
        let mut metrics = self.derived_reads.filesystem_read_metrics();
        metrics.filesystem_open_operations += self.native_filesystems.len() as u64;
        for filesystem in self.native_filesystems.values() {
            metrics.merge(filesystem.read_metrics());
        }
        metrics
    }

    pub fn rados_read_metrics(
        &self,
    ) -> ceph_reconstruction::ceph_reconstruction::RadosProviderReadMetrics {
        self.derived_runtime
            .as_ref()
            .map(|runtime| runtime.read_metrics())
            .unwrap_or_default()
    }

    pub(super) fn derived_runtime(&mut self) -> Result<&Arc<DerivedRbdRuntime>, FileServiceError> {
        if self.derived_runtime.is_none() {
            let runtime = build_derived_rbd_runtime(
                self.case_conn,
                self.case_root,
                self.case_id,
                self.data_source_id,
            )
            .map(Arc::new)
            .map_err(|error| FileServiceError::other(error.to_string()))?;
            self.derived_runtime = Some(runtime);
        }
        self.derived_runtime
            .as_ref()
            .expect("prepared RBD runtime")
            .validate()?;
        self.derived_runtime
            .as_ref()
            .ok_or_else(|| FileServiceError::other("Derived RBD runtime was not initialized"))
    }

    pub(super) fn descriptor_for_hint(
        &mut self,
        hint: &SourceReadFileHint,
        partition_index: usize,
        source_kind: String,
        source_path: String,
    ) -> Result<PreviewDescriptor, FileServiceError> {
        if hint.data_source_id != *self.data_source_id {
            return Err(FileServiceError::security(
                "Source-read hint does not belong to the bound data source",
            ));
        }
        let partition_candidates =
            self.partition_candidates_for(hint, partition_index, &source_kind)?;
        let selected = match partition_candidates.as_slice() {
            [] if matches!(
                source_kind.as_str(),
                "logical_directory"
                    | "logical_archive"
                    | "md_raid"
                    | "lvm_logical_volume"
                    | "btrfs_pool"
            ) =>
            {
                None
            }
            [selected] => Some(selected),
            _ => {
                return Err(FileServiceError::other(format!(
                    "Source-read descriptor requires exactly one partition candidate, found {}",
                    partition_candidates.len()
                )));
            }
        };
        let selected_partition_index =
            selected
                .map(|candidate| candidate.partition_index)
                .or_else(|| {
                    matches!(source_kind.as_str(), "md_raid" | "lvm_logical_volume")
                        .then_some(partition_index)
                });
        Ok(PreviewDescriptor {
            case_id: self.case_id.0.clone(),
            file_id: hint.file_id.0.clone(),
            source_kind,
            source_path,
            partition_index: selected_partition_index,
            filesystem_kind: selected.map(|candidate| candidate.filesystem_kind.clone()),
            path: hint.path.clone(),
            mime: None,
            size: hint.size,
            data_source_id: hint.data_source_id.0.clone(),
            partition_candidates,
            entry_size: hint.size,
            entry_modified_at: None,
            ceph_fs: None,
        })
    }

    pub(super) fn source_location(&mut self) -> Result<&(String, String), FileServiceError> {
        if self.source_location.is_none() {
            self.source_location =
                FileRepo::new(self.source_conn).find_data_source_location(self.data_source_id)?;
        }
        self.source_location
            .as_ref()
            .ok_or_else(|| FileServiceError::not_found("Data source not found"))
    }

    pub(super) fn partition_candidates_for(
        &mut self,
        hint: &SourceReadFileHint,
        partition_index: usize,
        source_kind: &str,
    ) -> Result<Vec<crate::file_service::viewer::PreviewPartitionCandidate>, FileServiceError> {
        if let Some(cached) = self.partition_candidates.get(&partition_index) {
            return Ok(cached.clone());
        }
        let entry = metadata::hint_file_entry(hint);
        let candidates = match source_kind {
            "e01" | "ceph_rbd" | "nested_range" | "raw" | "local_disk" | "android_sparse" => {
                crate::file_service::viewer::published_partition_candidates(
                    self.source_conn,
                    &entry,
                    Some(partition_index),
                )?
            }
            "logical_directory" | "logical_archive" | "md_raid" | "lvm_logical_volume"
            | "btrfs_pool" => Vec::new(),
            other => {
                return Err(FileServiceError::other(format!(
                    "Range reading is not yet wired for data source kind '{other}'"
                )))
            }
        };
        cache_partition_candidates(
            &mut self.partition_candidates,
            partition_index,
            candidates.clone(),
        );
        Ok(candidates)
    }
}
