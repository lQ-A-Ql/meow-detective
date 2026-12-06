use domain::CaseId;
use evidence_access::file_service::{self, MediaPreviewPlan};
use transport::dto::MediaUrlDto;

use super::EvidenceService;

impl EvidenceService {
    pub fn media_url(
        &self,
        connection: &rusqlite::Connection,
        case_root: &std::path::Path,
        case_id: &CaseId,
        file_id: &str,
    ) -> Result<MediaUrlDto, file_service::FileServiceError> {
        match file_service::media_preview_plan_for_source_case_with_bitlocker(
            &self.bitlocker,
            connection,
            case_root,
            case_id,
            file_id,
        )? {
            MediaPreviewPlan::Inline(dto) => Ok(dto),
            MediaPreviewPlan::Protocol {
                mime_type,
                size,
                can_read_ranges,
            } => {
                let handle = self.open(connection, case_root, case_id, file_id, None)?;
                Ok(MediaUrlDto {
                    mode: transport::dto::MediaPreviewModeDto::Protocol,
                    url: None,
                    handle_id: Some(handle.info.handle_id),
                    mime_type,
                    size,
                    can_read_ranges,
                })
            }
        }
    }
}
