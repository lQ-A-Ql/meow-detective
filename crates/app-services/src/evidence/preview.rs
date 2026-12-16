use domain::evidence_io::{BoundFilePreview, DocumentPreview, TextPreview};
use domain::evidence_lineage::EvidenceRef;
use domain::image_inspection::{ImageAnalysisReport, StegReport};
use domain::ntfs_preview::NtfsTechnicalFile;
use domain::CaseId;
use evidence_access::file_service;
use std::path::Path;

use super::EvidenceService;

impl EvidenceService {
    pub fn text_preview(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        case_root: &std::path::Path,
        case_id: &CaseId,
        handle_id: &str,
        max_bytes: Option<usize>,
    ) -> Result<BoundFilePreview<TextPreview>, file_service::FileServiceError> {
        file_service::session_preview::text_preview_for_session(
            &self.preview,
            &self.bitlocker,
            connection,
            case_root,
            case_id,
            handle_id,
            max_bytes,
        )
    }

    pub fn image_preview(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        case_root: &std::path::Path,
        case_id: &CaseId,
        handle_id: &str,
    ) -> Result<BoundFilePreview<domain::evidence_io::ImagePreview>, file_service::FileServiceError>
    {
        file_service::session_preview::image_preview_for_session(
            &self.preview,
            &self.bitlocker,
            connection,
            case_root,
            case_id,
            handle_id,
        )
    }

    pub fn document_preview(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        case_root: &std::path::Path,
        case_id: &CaseId,
        handle_id: &str,
    ) -> Result<BoundFilePreview<DocumentPreview>, file_service::FileServiceError> {
        file_service::session_preview::document_preview_for_session(
            &self.preview,
            &self.bitlocker,
            connection,
            case_root,
            case_id,
            handle_id,
        )
    }

    pub fn image_metadata_preview(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        case_root: &std::path::Path,
        case_id: &CaseId,
        handle_id: &str,
    ) -> Result<BoundFilePreview<ImageAnalysisReport>, file_service::FileServiceError> {
        file_service::session_preview::image_metadata_for_session(
            &self.preview,
            &self.bitlocker,
            connection,
            case_root,
            case_id,
            handle_id,
        )
    }

    pub fn image_steg_preview(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        case_root: &Path,
        case_id: &CaseId,
        handle_id: &str,
    ) -> Result<BoundFilePreview<StegReport>, file_service::FileServiceError> {
        file_service::session_preview::image_steg_for_session(
            &self.preview,
            &self.bitlocker,
            connection,
            case_root,
            case_id,
            handle_id,
        )
    }

    pub fn image_steg_for_ref(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        case_root: &Path,
        case_id: &CaseId,
        file_ref: &EvidenceRef,
    ) -> Result<BoundFilePreview<StegReport>, file_service::FileServiceError> {
        let opened = self.open(connection, case_root, case_id, file_ref, None)?;
        let result =
            self.image_steg_preview(connection, case_root, case_id, &opened.info.handle_id);
        let _ = self.close(case_id, &opened.info.handle_id);
        result
    }

    pub fn ntfs_preview(
        &self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        case_root: &std::path::Path,
        case_id: &CaseId,
        handle_id: &str,
    ) -> Result<BoundFilePreview<NtfsTechnicalFile>, file_service::FileServiceError> {
        file_service::session_preview::ntfs_for_session(
            &self.preview,
            &self.bitlocker,
            connection,
            case_root,
            case_id,
            handle_id,
        )
    }
}
