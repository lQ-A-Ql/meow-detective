use std::sync::Arc;

use domain::evidence_io::{BoundFileRange, FileRangeRequest, OpenedFile};
use domain::CaseId;
use evidence_access::bitlocker_runtime::BitLockerUnlockRegistry;
use evidence_access::file_service::{
    close_preview_session_for_case, open_preview_session_for_case_with_bitlocker,
    preview_session_binding, read_bound_preview_session_range_for_case,
};
pub use evidence_access::file_service::{FileServiceError, PreviewRuntimeRegistry};

pub struct EvidenceService {
    pub(super) preview: Arc<PreviewRuntimeRegistry>,
    pub(super) bitlocker: Arc<BitLockerUnlockRegistry>,
}

impl EvidenceService {
    pub fn new(
        preview: Arc<PreviewRuntimeRegistry>,
        bitlocker: Arc<BitLockerUnlockRegistry>,
    ) -> Self {
        Self { preview, bitlocker }
    }

    pub fn open(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        case_root: &std::path::Path,
        case_id: &CaseId,
        file_ref: &domain::evidence_lineage::EvidenceRef,
        expected: Option<&domain::structure::SourceBinding>,
    ) -> Result<OpenedFile, FileServiceError> {
        let info = open_preview_session_for_case_with_bitlocker(
            &self.bitlocker,
            &self.preview,
            connection,
            case_root,
            case_id,
            file_ref,
        )?;
        let binding =
            match preview_session_binding(&self.preview, case_id, &info.handle_id, expected) {
                Ok(binding) => binding,
                Err(error) => {
                    let _ = self.close(case_id, &info.handle_id);
                    return Err(error);
                }
            };
        Ok(OpenedFile { info, binding })
    }

    pub fn read(
        &self,
        case_id: &CaseId,
        request: &FileRangeRequest,
    ) -> Result<BoundFileRange, FileServiceError> {
        read_bound_preview_session_range_for_case(&self.preview, case_id, request)
    }

    pub fn close(&self, case_id: &CaseId, handle_id: &str) -> Result<bool, FileServiceError> {
        close_preview_session_for_case(&self.preview, case_id, handle_id)
    }
}
