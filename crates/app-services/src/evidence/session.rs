use domain::CaseId;
use evidence_access::file_service;

use super::EvidenceService;

impl EvidenceService {
    pub fn session_metadata(
        &self,
        case_id: &CaseId,
        handle_id: &str,
    ) -> Result<(u64, Option<String>), file_service::FileServiceError> {
        file_service::preview_session_metadata(&self.preview, case_id, handle_id)
    }
}
