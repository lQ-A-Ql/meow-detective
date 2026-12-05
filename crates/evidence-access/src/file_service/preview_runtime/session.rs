use std::sync::Mutex;

use ::ceph_reconstruction::ceph_reconstruction::PreparedCephFsFileReader;

use crate::file_service::{
    preview_runtime::prepared_ceph::{PreparedCephFile, SharedPreparedFilesystem},
    preview_runtime::PreparedFile,
    viewer::PreviewDescriptor,
    FileServiceError,
};

enum PreparedPreview {
    Filesystem(Box<Mutex<PreparedFile>>),
    Rbd(Mutex<PreparedCephFile>),
    CephFs(Box<Mutex<PreparedCephFsFileReader>>),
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
    pub fn routed(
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

    pub fn read_prepared_range(
        &self,
        offset: u64,
        length: usize,
    ) -> Result<Option<Vec<u8>>, FileServiceError> {
        if let Some(scope) = &self.read_scope {
            scope.validate()?;
        }
        let Some(prepared) = &self.prepared else {
            return Ok(None);
        };
        let bytes = match prepared {
            PreparedPreview::Filesystem(prepared) => prepared
                .lock()
                .map_err(|_| FileServiceError::other("Preview session lock is poisoned"))?
                .read_range(offset, length)
                .map(Some),
            PreparedPreview::Rbd(prepared) => prepared
                .lock()
                .map_err(|_| FileServiceError::other("Preview session lock is poisoned"))?
                .read_range(offset, length)
                .map(Some),
            PreparedPreview::CephFs(prepared) => prepared
                .lock()
                .map_err(|_| FileServiceError::other("CephFS preview session lock is poisoned"))?
                .read_range(offset, length)
                .map(Some)
                .map_err(Into::into),
        }?;
        if let Some(scope) = &self.read_scope {
            scope.validate()?;
        }
        Ok(bytes)
    }
}
