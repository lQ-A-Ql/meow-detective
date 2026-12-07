use domain::evidence_io::{DocumentPreview, TextPreview};
use domain::registry_browser::RegistryBrowserKey;
use domain::{evidence_io::BoundFilePreview, CaseId};
use evidence_access::file_service;
use fs_ntfs::NtfsTechnicalFile;
use image_inspection::{ImageAnalysisReport, StegReport};

use super::EvidenceService;

impl EvidenceService {
    pub fn text_preview(
        &self,
        connection: &rusqlite::Connection,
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
        connection: &rusqlite::Connection,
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
        connection: &rusqlite::Connection,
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
        connection: &rusqlite::Connection,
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
        connection: &rusqlite::Connection,
        case_root: &std::path::Path,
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

    pub fn ntfs_preview(
        &self,
        connection: &rusqlite::Connection,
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

    pub fn registry_preview(
        &self,
        connection: &rusqlite::Connection,
        case_root: &std::path::Path,
        case_id: &CaseId,
        handle_id: &str,
        key_path: &str,
    ) -> Result<BoundFilePreview<RegistryBrowserKey>, file_service::FileServiceError> {
        file_service::session_preview::registry_for_session(
            &self.preview,
            &self.bitlocker,
            connection,
            case_root,
            case_id,
            handle_id,
            key_path,
        )
    }
}
