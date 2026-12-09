use domain::CaseId;
use domain::{evidence_lineage::EvidenceRef, file_catalog::FileExtractionResult};
use evidence_access::file_service;

use super::EvidenceService;

impl EvidenceService {
    pub fn extract(
        &self,
        connection: &rusqlite::Connection,
        case_root: &std::path::Path,
        case_id: &CaseId,
        file_ref: &EvidenceRef,
        destination: &std::path::Path,
        overwrite: bool,
        progress: &mut dyn FnMut(file_service::FileExtractionProgressUpdate),
    ) -> Result<FileExtractionResult, file_service::FileServiceError> {
        file_service::extract_file_for_case_with_audit(
            &self.bitlocker,
            file_service::CaseFileExtractionRequest {
                case_conn: connection,
                case_root,
                case_id,
                file_ref,
                destination_path: destination,
                overwrite,
                destination_scope: file_service::FileExtractionDestinationScope::External,
            },
            progress,
        )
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
