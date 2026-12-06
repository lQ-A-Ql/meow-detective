use domain::CaseId;
use evidence_access::file_service;
use transport::dto::{
    DocumentPreviewDto, ImageMetadataDto, ImagePreviewDto, ImageStegDto, NtfsTechnicalFileDto,
    RegistryBrowserKeyDto, TextPreviewDto,
};

use super::EvidenceService;

impl EvidenceService {
    pub fn text(
        &self,
        connection: &rusqlite::Connection,
        case_root: &std::path::Path,
        case_id: &CaseId,
        file_id: &str,
        max_bytes: Option<usize>,
    ) -> Result<TextPreviewDto, file_service::FileServiceError> {
        file_service::text_preview_for_source_case_with_bitlocker(
            &self.bitlocker,
            connection,
            case_root,
            case_id,
            file_id,
            max_bytes,
        )
    }

    pub fn image(
        &self,
        connection: &rusqlite::Connection,
        case_root: &std::path::Path,
        case_id: &CaseId,
        file_id: &str,
    ) -> Result<ImagePreviewDto, file_service::FileServiceError> {
        file_service::image_preview_for_source_case_with_bitlocker(
            &self.bitlocker,
            connection,
            case_root,
            case_id,
            file_id,
        )
    }

    pub fn document(
        &self,
        connection: &rusqlite::Connection,
        case_root: &std::path::Path,
        case_id: &CaseId,
        file_id: &str,
    ) -> Result<DocumentPreviewDto, file_service::FileServiceError> {
        file_service::document_preview_for_source_case_with_bitlocker(
            &self.bitlocker,
            connection,
            case_root,
            case_id,
            file_id,
        )
    }

    pub fn image_metadata(
        &self,
        connection: &rusqlite::Connection,
        case_root: &std::path::Path,
        case_id: &CaseId,
        file_id: &str,
    ) -> Result<ImageMetadataDto, file_service::FileServiceError> {
        file_service::image_metadata_for_source_case_with_bitlocker(
            &self.bitlocker,
            connection,
            case_root,
            case_id,
            file_id,
        )
    }

    pub fn image_steg(
        &self,
        connection: &rusqlite::Connection,
        case_root: &std::path::Path,
        case_id: &CaseId,
        file_id: &str,
    ) -> Result<ImageStegDto, file_service::FileServiceError> {
        file_service::image_steg_for_source_case_with_bitlocker(
            &self.bitlocker,
            connection,
            case_root,
            case_id,
            file_id,
        )
    }

    pub fn ntfs(
        &self,
        connection: &rusqlite::Connection,
        case_root: &std::path::Path,
        case_id: &CaseId,
        file_id: &str,
    ) -> Result<NtfsTechnicalFileDto, file_service::FileServiceError> {
        file_service::inspect_ntfs_file_for_case(
            &self.bitlocker,
            connection,
            case_root,
            case_id,
            file_id,
        )
    }

    pub fn registry(
        &self,
        connection: &rusqlite::Connection,
        case_root: &std::path::Path,
        case_id: &CaseId,
        file_id: &str,
        key_path: &str,
    ) -> Result<RegistryBrowserKeyDto, file_service::FileServiceError> {
        file_service::browse_registry_key_for_case(
            &self.bitlocker,
            connection,
            case_root,
            case_id,
            file_id,
            key_path,
        )
    }
}
