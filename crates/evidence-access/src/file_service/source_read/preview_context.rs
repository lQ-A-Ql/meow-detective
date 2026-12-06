//! preview context support for source-bound reads.
use super::*;
impl PreviewReadContext for SourceReadContext<'_> {
    fn wrap_content_reader(
        &mut self,
        reader: Box<dyn std::io::Read>,
    ) -> Result<Box<dyn std::io::Read>, FileServiceError> {
        self.wrap_content(reader)
    }
    fn validate_read_scope(&mut self) -> Result<(), FileServiceError> {
        self.validate_scope()
    }
    fn conn(&self) -> &rusqlite::Connection {
        self.source_conn
    }

    fn case_id(&self) -> &str {
        &self.case_id.0
    }

    fn get_cached_preview_descriptor(&mut self, key: &str) -> Option<Value> {
        self.state.descriptors.get(key).cloned()
    }

    fn set_cached_preview_descriptor(&mut self, key: &str, value: &Value) {
        cache_preview_descriptor(&mut self.state.descriptors, key, value);
    }

    fn open_evidence_reader(
        &mut self,
        descriptor: &PreviewDescriptor,
    ) -> Result<Box<dyn evidence_core::EvidenceReader>, FileServiceError> {
        self.validate_scope()?;
        if descriptor.data_source_id != self.data_source_id.0 {
            return Err(FileServiceError::security(
                "Evidence descriptor does not belong to the bound data source",
            ));
        }
        if descriptor.source_kind == "ceph_rbd" {
            return self
                .derived_runtime()?
                .open_reader()
                .map_err(|error| FileServiceError::other(error.to_string()));
        }
        if descriptor.source_kind == "nested_range" {
            use evidence_core::EvidenceReaderFactory;
            return crate::source_runtime::nested_range::NestedRangeFactory::for_source(
                self.case_conn,
                self.case_root,
                self.case_id,
                self.data_source_id,
            )?
            .open_reader()
            .map_err(FileServiceError::Io);
        }
        let reader = open_host_evidence_reader(
            &descriptor.source_kind,
            Path::new(&descriptor.source_path),
            &self.case_id.0,
        )?;
        match &self.state.read_scope {
            Some(scope) if self.state.bounded_readers => {
                scope.wrap_for_bounded_read(reader).map_err(Into::into)
            }
            Some(scope) => scope.wrap(reader).map_err(Into::into),
            None => Ok(reader),
        }
    }

    fn open_candidate_block_reader(
        &mut self,
        descriptor: &PreviewDescriptor,
        candidate: &crate::file_service::viewer::PreviewPartitionCandidate,
    ) -> Result<(Box<dyn evidence_core::EvidenceReader>, u64, String), FileServiceError> {
        self.validate_scope()?;
        bitlocker::open_candidate_block_reader(self, descriptor, candidate)
    }

    fn is_bitlocker_candidate(
        &self,
        candidate: &crate::file_service::viewer::PreviewPartitionCandidate,
    ) -> Result<bool, FileServiceError> {
        bitlocker::is_bitlocker_candidate(self, candidate)
    }

    fn read_cephfs_range(
        &mut self,
        descriptor: &PreviewDescriptor,
        offset: u64,
        length: usize,
    ) -> Result<Option<Vec<u8>>, FileServiceError> {
        if descriptor.source_kind != "ceph_fs" {
            return Ok(None);
        }
        if descriptor.data_source_id != self.data_source_id.0 {
            return Err(FileServiceError::security(
                "CephFS descriptor does not belong to the bound data source",
            ));
        }
        let cephfs = descriptor.ceph_fs.as_ref().ok_or_else(|| {
            FileServiceError::other("CephFS preview descriptor is missing its file locator")
        })?;
        let cache_key = descriptor.file_id.clone();
        if self
            .state
            .cephfs_readers
            .get(&cache_key)
            .is_some_and(|reader| reader.projection_sha256() != cephfs.projection_sha256)
        {
            self.state.cephfs_readers.remove(&cache_key);
        }
        if !self.state.cephfs_readers.contains_key(&cache_key) {
            if self.state.cephfs_readers.len() >= MAX_CEPHFS_PREPARED_READERS {
                self.state.cephfs_readers.clear();
            }
            let reader = open_cephfs_file_reader(
                self.case_conn,
                self.case_root,
                self.case_id,
                self.data_source_id,
                &crate::file_service::cephfs_adapter::file_read_request(descriptor)?,
            )?;
            self.state.cephfs_readers.insert(cache_key.clone(), reader);
        }
        self.state
            .cephfs_readers
            .get_mut(&cache_key)
            .ok_or_else(|| FileServiceError::other("CephFS reader cache insertion failed"))?
            .read_range(offset, length)
            .map(Some)
            .map_err(Into::into)
    }
}

impl SourceReadContext<'_> {
    pub(crate) fn open_candidate_for_bounded_read(
        &mut self,
        descriptor: &PreviewDescriptor,
        candidate: &crate::file_service::viewer::PreviewPartitionCandidate,
    ) -> Result<(Box<dyn evidence_core::EvidenceReader>, u64, String), FileServiceError> {
        let previous = std::mem::replace(&mut self.state.bounded_readers, true);
        let result = self.open_candidate_block_reader(descriptor, candidate);
        self.state.bounded_readers = previous;
        result
    }
}
