use std::sync::Mutex;

use ::ceph_reconstruction::ceph_reconstruction::PreparedCephFsFileReader;

use crate::file_service::{
    preview_runtime::prepared_ceph::{PreparedCephFile, SharedPreparedFilesystem},
    preview_runtime::{PreparedFile, PreparedSourceFile},
    viewer::PreviewDescriptor,
    FileServiceError,
};

enum PreparedPreview {
    Filesystem(Box<Mutex<PreparedFile>>),
    Rbd(Mutex<PreparedCephFile>),
    CephFs(Box<Mutex<PreparedCephFsFileReader>>),
    Source(Box<Mutex<PreparedSourceFile>>),
}

pub struct PreviewSession {
    case_id: String,
    data_source_id: String,
    global_file_id: String,
    size: u64,
    mime: Option<String>,
    runtime_fingerprint: Option<String>,
    read_scope: Option<source_kernel::source_runtime::read_scope::SourceReadScope>,
    prepared: Option<PreparedPreview>,
}

impl PreviewSession {
    pub(crate) fn read_scope(
        &self,
    ) -> Result<source_kernel::source_runtime::read_scope::SourceReadScope, FileServiceError> {
        self.read_scope
            .clone()
            .ok_or_else(|| FileServiceError::other("Preview session has no source binding"))
    }

    pub(crate) fn source_revision(
        &self,
    ) -> Result<domain::structure::SourceRevisionRef, FileServiceError> {
        self.read_scope
            .as_ref()
            .map(|scope| scope.source().clone())
            .ok_or_else(|| FileServiceError::other("Preview session has no source binding"))
    }

    pub(crate) fn binding(
        &self,
        expected: Option<&domain::structure::SourceBinding>,
    ) -> Result<domain::structure::SourceBinding, FileServiceError> {
        let scope = self
            .read_scope
            .as_ref()
            .ok_or_else(|| FileServiceError::other("Preview session has no source binding"))?;
        source_kernel::source_runtime::read_scope::require_match(scope, expected)?;
        Ok(source_kernel::source_runtime::read_scope::binding_for_scope(scope))
    }

    pub fn metadata_only(
        case_id: String,
        data_source_id: String,
        global_file_id: String,
        size: u64,
        mime: Option<String>,
    ) -> Self {
        Self {
            case_id,
            data_source_id,
            global_file_id,
            size,
            mime,
            runtime_fingerprint: None,
            read_scope: None,
            prepared: None,
        }
    }

    pub fn prepared_ceph(
        case_id: String,
        global_file_id: String,
        size: u64,
        mime: Option<String>,
        runtime_fingerprint: String,
        filesystem: SharedPreparedFilesystem,
        descriptor: &PreviewDescriptor,
    ) -> Result<Self, FileServiceError> {
        let data_source_id = descriptor.data_source_id.clone();
        let prepared_ceph = PreparedCephFile::open(filesystem, descriptor)?;
        Ok(Self {
            case_id,
            data_source_id,
            global_file_id,
            size,
            mime,
            runtime_fingerprint: Some(runtime_fingerprint),
            read_scope: None,
            prepared: Some(PreparedPreview::Rbd(Mutex::new(prepared_ceph))),
        })
    }

    pub(crate) fn prepared_file(
        case_id: String,
        data_source_id: String,
        global_file_id: String,
        size: u64,
        mime: Option<String>,
        file: PreparedFile,
    ) -> Self {
        Self {
            case_id,
            data_source_id,
            global_file_id,
            size,
            mime,
            runtime_fingerprint: None,
            read_scope: None,
            prepared: Some(PreparedPreview::Filesystem(Box::new(Mutex::new(file)))),
        }
    }

    pub(crate) fn prepared_source(
        case_id: String,
        data_source_id: String,
        global_file_id: String,
        size: u64,
        mime: Option<String>,
        file: PreparedSourceFile,
    ) -> Self {
        Self {
            case_id,
            data_source_id,
            global_file_id,
            size,
            mime,
            runtime_fingerprint: None,
            read_scope: None,
            prepared: Some(PreparedPreview::Source(Box::new(Mutex::new(file)))),
        }
    }

    pub fn prepared_cephfs(
        case_id: String,
        global_file_id: String,
        size: u64,
        mime: Option<String>,
        descriptor: &PreviewDescriptor,
        reader: PreparedCephFsFileReader,
    ) -> Self {
        let runtime_fingerprint = reader.lineage_fingerprint().to_string();
        Self {
            case_id,
            data_source_id: descriptor.data_source_id.clone(),
            global_file_id,
            size,
            mime,
            runtime_fingerprint: Some(runtime_fingerprint),
            read_scope: None,
            prepared: Some(PreparedPreview::CephFs(Box::new(Mutex::new(reader)))),
        }
    }

    pub fn case_id(&self) -> &str {
        &self.case_id
    }

    pub fn data_source_id(&self) -> &str {
        &self.data_source_id
    }

    pub fn global_file_id(&self) -> &str {
        &self.global_file_id
    }

    pub fn size(&self) -> u64 {
        self.size
    }

    pub fn mime(&self) -> Option<&str> {
        self.mime.as_deref()
    }

    pub fn runtime_fingerprint(&self) -> Option<&str> {
        self.runtime_fingerprint.as_deref()
    }

    pub(crate) fn with_read_scope(
        mut self,
        scope: source_kernel::source_runtime::read_scope::SourceReadScope,
    ) -> Self {
        self.read_scope = Some(scope);
        self
    }

    pub(crate) fn validate_read_scope(&self) -> Result<(), FileServiceError> {
        if let Some(scope) = &self.read_scope {
            scope.validate_cached()?;
        }
        Ok(())
    }

    pub fn read_range(&self, offset: u64, length: usize) -> Result<Vec<u8>, FileServiceError> {
        self.validate_read_scope()?;
        let prepared = self.prepared.as_ref().ok_or_else(|| {
            FileServiceError::Unsupported("Preview session has no content reader".into())
        })?;
        let mut bytes = match prepared {
            PreparedPreview::Filesystem(prepared) => prepared
                .lock()
                .map_err(|_| FileServiceError::other("Preview session lock is poisoned"))?
                .read_range(offset, length),
            PreparedPreview::Rbd(prepared) => prepared
                .lock()
                .map_err(|_| FileServiceError::other("Preview session lock is poisoned"))?
                .read_range(offset, length),
            PreparedPreview::CephFs(prepared) => prepared
                .lock()
                .map_err(|_| FileServiceError::other("CephFS preview session lock is poisoned"))?
                .read_range(offset, length)
                .map_err(Into::into),
            PreparedPreview::Source(prepared) => prepared
                .lock()
                .map_err(|_| FileServiceError::other("Source preview session lock is poisoned"))?
                .read_range(offset, length),
        }?;
        if let Err(error) = self.validate_read_scope() {
            bytes.fill(0);
            return Err(error);
        }
        Ok(bytes)
    }
}
