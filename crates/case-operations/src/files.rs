use domain::{
    evidence_io::{BoundFilePreview, BoundFileRange, FileRangeRequest, OpenedFile},
    evidence_lineage::EvidenceRef,
    file_catalog::{FileEntryRow, FileExtractionResult, FileRowsPage, FileRowsRequest},
    image_inspection::StegReport,
    source_query::DataSourceSummary,
    structure::SourceBinding,
    CaseId, DataSourceId,
};
use evidence_access::file_service::{CaseFileExtractionRequest, FileServiceError};
use evidence_access::{
    bitlocker_runtime::BitLockerUnlockRegistry, file_service::PreviewRuntimeRegistry,
};
use persistence_sqlite::CaseReadView;
use persistence_sqlite::CaseWriteAccess;
use std::path::{Path, PathBuf};
use std::sync::Arc;

#[derive(Clone, Copy)]
pub struct FileCase<'a> {
    pub connection: CaseReadView<'a>,
    pub root: &'a Path,
    pub id: &'a CaseId,
}

pub struct FileWriteCase<'a> {
    connection: &'a dyn CaseWriteAccess,
    root: &'a Path,
    id: &'a CaseId,
}

impl<'a> FileWriteCase<'a> {
    pub fn new(
        connection: &'a dyn CaseWriteAccess,
        root: &'a Path,
        id: &'a CaseId,
    ) -> Result<Self, crate::CaseBindingError> {
        crate::verify_case_binding(&connection.read(), root, id)?;
        Ok(Self {
            connection,
            root,
            id,
        })
    }

    pub fn read(&self) -> FileCase<'_> {
        FileCase {
            connection: self.connection.read(),
            root: self.root,
            id: self.id,
        }
    }

    pub fn extraction<'b>(
        &'b self,
        file_ref: &'b EvidenceRef,
        destination_path: &'b Path,
        overwrite: bool,
        destination_scope: evidence_access::file_service::FileExtractionDestinationScope,
    ) -> CaseFileExtractionRequest<'b, dyn CaseWriteAccess + 'b> {
        CaseFileExtractionRequest {
            case_conn: self.connection,
            case_root: self.root,
            case_id: self.id,
            file_ref,
            destination_path,
            overwrite,
            destination_scope,
        }
    }
}

#[derive(Clone, Copy)]
pub struct FileRuntime<'a> {
    pub preview: &'a Arc<PreviewRuntimeRegistry>,
    pub bitlocker: &'a Arc<BitLockerUnlockRegistry>,
}

/// Case-bound catalog and file operations supplied by the application host.
pub trait FileOperations {
    fn file_sources(&self, case: FileCase<'_>) -> Result<Vec<DataSourceSummary>, FileServiceError>;

    fn source_rows(
        &self,
        case: FileCase<'_>,
        source: &DataSourceId,
        request: &FileRowsRequest,
    ) -> Result<FileRowsPage, FileServiceError>;

    fn file_metadata(
        &self,
        case: FileCase<'_>,
        file_ref: &EvidenceRef,
    ) -> Result<FileEntryRow, FileServiceError>;

    fn image_steg_for_ref(
        &self,
        runtime: FileRuntime<'_>,
        case: FileCase<'_>,
        file_ref: &EvidenceRef,
    ) -> Result<BoundFilePreview<StegReport>, FileServiceError>;

    fn open_file(
        &self,
        runtime: FileRuntime<'_>,
        case: FileCase<'_>,
        file_ref: &EvidenceRef,
        expected: Option<&SourceBinding>,
    ) -> Result<OpenedFile, FileServiceError>;

    fn read_file(
        &self,
        runtime: FileRuntime<'_>,
        case_id: &CaseId,
        request: &FileRangeRequest,
    ) -> Result<BoundFileRange, FileServiceError>;

    fn close_file(
        &self,
        runtime: FileRuntime<'_>,
        case_id: &CaseId,
        handle_id: &str,
    ) -> Result<bool, FileServiceError>;

    fn extract_file(
        &self,
        runtime: FileRuntime<'_>,
        request: CaseFileExtractionRequest<'_, dyn CaseWriteAccess + '_>,
    ) -> Result<FileExtractionResult, FileServiceError>;

    fn resolve_managed_export(
        &self,
        case: FileCase<'_>,
        file_ref: &EvidenceRef,
        namespace: &str,
        relative_path: Option<&str>,
    ) -> Result<PathBuf, FileServiceError>;
}
