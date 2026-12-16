use evidence_access::file_service::{self, HexScanOutcome};

use super::{EvidenceContext, EvidenceService};

impl EvidenceService {
    pub fn scan(
        &self,
        context: &EvidenceContext<'_>,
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
                case_conn: &context.connection,
                case_root: context.case_root,
                case_id: context.case_id,
                file_ref,
            },
            pattern,
            max_matches,
            cancel,
            progress,
        )
    }
}
