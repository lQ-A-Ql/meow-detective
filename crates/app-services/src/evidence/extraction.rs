use domain::file_catalog::FileExtractionResult;
use evidence_access::file_service;

use super::EvidenceService;

impl EvidenceService {
    pub fn extract(
        &self,
        request: file_service::CaseFileExtractionRequest<'_>,
        progress: &mut dyn FnMut(file_service::FileExtractionProgressUpdate),
    ) -> Result<FileExtractionResult, file_service::FileServiceError> {
        file_service::extract_file_for_case_with_audit(&self.bitlocker, request, progress)
    }

    pub fn record_extraction_audit(
        connection: &rusqlite::Connection,
        case_id: Option<&str>,
        file_id: &str,
        details: &serde_json::Value,
    ) -> Result<(), file_service::FileServiceError> {
        file_service::record_file_extraction_audit(connection, case_id, file_id, details)
    }
}
