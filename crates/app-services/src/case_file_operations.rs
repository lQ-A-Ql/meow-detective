use crate::evidence::{self, EvidenceContext, EvidenceService};
use case_operations::{FileCase, FileOperations, FileRuntime};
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
use persistence_sqlite::CaseWriteAccess;
use std::path::PathBuf;

fn catalog(case: FileCase<'_>) -> EvidenceContext<'_> {
    EvidenceContext {
        connection: case.connection,
        case_root: case.root,
        case_id: case.id,
    }
}

fn service(runtime: FileRuntime<'_>) -> EvidenceService {
    EvidenceService::new(runtime.preview.clone(), runtime.bitlocker.clone())
}

impl FileOperations for crate::CaseOperations {
    fn file_sources(&self, case: FileCase<'_>) -> Result<Vec<DataSourceSummary>, FileServiceError> {
        evidence::sources(&case.connection, case.root, case.id)
    }

    fn source_rows(
        &self,
        case: FileCase<'_>,
        source: &DataSourceId,
        request: &FileRowsRequest,
    ) -> Result<FileRowsPage, FileServiceError> {
        evidence::source_rows(&catalog(case), source, request)
    }

    fn file_metadata(
        &self,
        case: FileCase<'_>,
        file_ref: &EvidenceRef,
    ) -> Result<FileEntryRow, FileServiceError> {
        evidence::metadata(&catalog(case), file_ref)
    }

    fn image_steg_for_ref(
        &self,
        runtime: FileRuntime<'_>,
        case: FileCase<'_>,
        file_ref: &EvidenceRef,
    ) -> Result<BoundFilePreview<StegReport>, FileServiceError> {
        service(runtime).image_steg_for_ref(&case.connection, case.root, case.id, file_ref)
    }

    fn open_file(
        &self,
        runtime: FileRuntime<'_>,
        case: FileCase<'_>,
        file_ref: &EvidenceRef,
        expected: Option<&SourceBinding>,
    ) -> Result<OpenedFile, FileServiceError> {
        service(runtime).open(&case.connection, case.root, case.id, file_ref, expected)
    }

    fn read_file(
        &self,
        runtime: FileRuntime<'_>,
        case_id: &CaseId,
        request: &FileRangeRequest,
    ) -> Result<BoundFileRange, FileServiceError> {
        service(runtime).read(case_id, request)
    }

    fn close_file(
        &self,
        runtime: FileRuntime<'_>,
        case_id: &CaseId,
        handle_id: &str,
    ) -> Result<bool, FileServiceError> {
        service(runtime).close(case_id, handle_id)
    }

    fn extract_file(
        &self,
        runtime: FileRuntime<'_>,
        request: CaseFileExtractionRequest<'_, dyn CaseWriteAccess + '_>,
    ) -> Result<FileExtractionResult, FileServiceError> {
        service(runtime).extract(request, &mut |_| {})
    }

    fn resolve_managed_export(
        &self,
        case: FileCase<'_>,
        file_ref: &EvidenceRef,
        namespace: &str,
        relative_path: Option<&str>,
    ) -> Result<PathBuf, FileServiceError> {
        evidence::resolve_managed_export_destination(
            &case.connection,
            case.root,
            case.id,
            file_ref,
            namespace,
            relative_path,
        )
    }
}
