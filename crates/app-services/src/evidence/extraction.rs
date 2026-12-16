use domain::evidence_lineage::EvidenceRef;
use domain::file_catalog::FileExtractionResult;
use domain::CaseId;
use evidence_access::file_service;
use std::path::{Path, PathBuf};

use super::EvidenceService;

impl EvidenceService {
    pub fn extract<C: persistence_sqlite::CaseWriteAccess + ?Sized>(
        &self,
        request: file_service::CaseFileExtractionRequest<'_, C>,
        progress: &mut dyn FnMut(file_service::FileExtractionProgressUpdate),
    ) -> Result<FileExtractionResult, file_service::FileServiceError> {
        file_service::extract_file_for_case_with_audit(&self.bitlocker, request, progress)
    }

    pub fn record_extraction_audit(
        connection: &(impl persistence_sqlite::CaseWriteAccess + ?Sized),
        case_id: Option<&str>,
        file_id: &str,
        details: &serde_json::Value,
    ) -> Result<(), file_service::FileServiceError> {
        file_service::record_file_extraction_audit(connection, case_id, file_id, details)
    }
}

pub fn resolve_managed_export_destination(
    case_conn: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    file_ref: &EvidenceRef,
    export_namespace: &str,
    relative_path: Option<&str>,
) -> Result<PathBuf, file_service::FileServiceError> {
    file_service::resolve_managed_export_destination(
        case_conn,
        case_root,
        case_id,
        file_ref,
        export_namespace,
        relative_path,
    )
}
