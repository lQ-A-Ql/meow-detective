use domain::{evidence_io::BoundFilePreview, evidence_io::MediaPreview, CaseId};
use evidence_access::file_service;

use super::EvidenceService;

impl EvidenceService {
    pub fn media_preview(
        &self,
        case_id: &CaseId,
        handle_id: &str,
    ) -> Result<BoundFilePreview<MediaPreview>, file_service::FileServiceError> {
        file_service::session_preview::media_preview_for_session(&self.preview, case_id, handle_id)
    }
}
