use super::EvidenceContext;
use domain::{
    evidence_io::{BoundFilePreview, BoundFileRange, FileRangeRequest, MediaPreview, OpenedFile},
    evidence_lineage::EvidenceRef,
    file_catalog::FileExtractionResult,
    source_query::{DataSourceSummary, RecentObject},
    CaseId,
};
pub use evidence_access::file_service::{FileServiceError, PreviewRuntimeRegistry};
use evidence_access::{
    bitlocker_runtime::BitLockerUnlockRegistry,
    file_service::{
        self, close_preview_session_for_case, open_preview_session_for_case_with_bitlocker,
        preview_session_binding, read_bound_preview_session_range_for_case, HexScanOutcome,
    },
};
use std::{
    path::{Path, PathBuf},
    sync::Arc,
};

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
        persistence_source::runtime::with_read_request(|| {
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
        })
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

impl EvidenceService {
    pub fn media_preview(
        &self,
        case_id: &CaseId,
        handle_id: &str,
    ) -> Result<BoundFilePreview<MediaPreview>, file_service::FileServiceError> {
        file_service::media_preview_for_session(&self.preview, case_id, handle_id)
    }
}

impl EvidenceService {
    pub fn session_metadata(
        &self,
        case_id: &CaseId,
        handle_id: &str,
    ) -> Result<(u64, Option<String>), file_service::FileServiceError> {
        file_service::preview_session_metadata(&self.preview, case_id, handle_id)
    }
}

pub fn recent(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &std::path::Path,
    case_id: &CaseId,
) -> Result<Vec<RecentObject>, file_service::FileServiceError> {
    file_service::get_recent_objects_for_case(connection, case_root, case_id)
}

pub fn sources(
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    case_root: &std::path::Path,
    case_id: &CaseId,
) -> Result<Vec<DataSourceSummary>, file_service::FileServiceError> {
    file_service::get_data_sources_for_case(connection, case_root, case_id)
}

pub fn rename(
    connection: &mut persistence_sqlite::CaseWriteSession,
    data_source_id: &str,
    name: &str,
) -> Result<(), file_service::FileServiceError> {
    connection.with_immediate_tx(|transaction| {
        file_service::rename_data_source_real(transaction, data_source_id, name)
    })
}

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
