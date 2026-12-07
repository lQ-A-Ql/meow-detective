use domain::CaseId;
use evidence_access::file_service::{self, HexScanOutcome};

use super::EvidenceService;

impl EvidenceService {
    pub fn scan(
        &self,
        connection: &rusqlite::Connection,
        case_root: &std::path::Path,
        case_id: &CaseId,
        file_ref: &domain::evidence_lineage::EvidenceRef,
        pattern: &[u8],
        max_matches: usize,
        cancel: &std::sync::atomic::AtomicBool,
        progress: &mut dyn FnMut(file_service::HexScanProgress<'_>),
    ) -> Result<HexScanOutcome, file_service::FileServiceError> {
        file_service::scan_preview_session_bytes(
            file_service::HexScanSessionRequest {
                bitlocker_runtime: &self.bitlocker,
                registry: &self.preview,
                case_conn: connection,
                case_root,
                case_id,
                file_ref,
            },
            pattern,
            max_matches,
            cancel,
            progress,
        )
    }
}
