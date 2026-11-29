//! prepared support for source-bound reads.
use super::*;
impl PreparedSourceReadState {
    pub fn filesystem_read_metrics(&self) -> evidence_core::FileSystemReadMetrics {
        self.derived_reads.filesystem_read_metrics()
    }

    pub fn new(
        case_id: impl Into<String>,
        data_source_id: DataSourceId,
        derived_runtime: Arc<DerivedRbdRuntime>,
    ) -> Self {
        Self {
            case_id: case_id.into(),
            data_source_id,
            descriptors: HashMap::new(),
            derived_runtime,
            derived_reads: DerivedSourceReadCache::default(),
        }
    }

    pub fn read_file_header_by_id(
        &mut self,
        source_conn: &rusqlite::Connection,
        file_id: &FileEntryId,
        max_bytes: usize,
    ) -> Result<Vec<u8>, FileServiceError> {
        let descriptor = {
            let mut context = PreparedSourceReadContext {
                source_conn,
                state: self,
            };
            descriptor_for_file_with_cache(&mut context, file_id)?
        };
        self.derived_reads.read_file_header(
            source_conn,
            &self.data_source_id,
            &self.derived_runtime,
            &descriptor,
            max_bytes,
        )
    }
}

impl SourceReadContext<'_> {
    pub fn with_prepared_rbd_state(
        mut self,
        state: PreparedSourceReadState,
    ) -> Result<Self, FileServiceError> {
        if state.case_id != self.case_id.0
            || state.data_source_id != *self.data_source_id
            || state.derived_runtime.data_source_id() != self.data_source_id
        {
            return Err(FileServiceError::security(
                "prepared RBD state belongs to another source or case",
            ));
        }
        state.derived_runtime.validate()?;
        self.descriptors = state.descriptors;
        self.derived_runtime = Some(state.derived_runtime);
        self.derived_reads = state.derived_reads;
        Ok(self)
    }

    pub fn into_prepared_rbd_state(self) -> Option<PreparedSourceReadState> {
        self.derived_runtime.map(|runtime| PreparedSourceReadState {
            case_id: self.case_id.0.clone(),
            data_source_id: self.data_source_id.clone(),
            descriptors: self.descriptors,
            derived_runtime: runtime,
            derived_reads: self.derived_reads,
        })
    }
}

struct PreparedSourceReadContext<'a> {
    source_conn: &'a rusqlite::Connection,
    state: &'a mut PreparedSourceReadState,
}

impl PreviewReadContext for PreparedSourceReadContext<'_> {
    fn validate_read_scope(&mut self) -> Result<(), FileServiceError> {
        self.state.derived_runtime.validate().map_err(Into::into)
    }
    fn conn(&self) -> &rusqlite::Connection {
        self.source_conn
    }

    fn case_id(&self) -> &str {
        &self.state.case_id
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
        if descriptor.data_source_id != self.state.data_source_id.0 {
            return Err(FileServiceError::security(
                "Evidence descriptor does not belong to the bound data source",
            ));
        }
        if descriptor.source_kind != "ceph_rbd" {
            return Err(FileServiceError::security(
                "Prepared derived-source reader received a non-RBD descriptor",
            ));
        }
        self.state
            .derived_runtime
            .open_reader()
            .map_err(|error| FileServiceError::other(error.to_string()))
    }
}
