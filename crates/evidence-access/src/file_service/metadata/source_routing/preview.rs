use std::path::Path;

use domain::CaseId;
use rusqlite::Connection;

use crate::file_service::{
    viewer::{
        image_metadata_for_file, image_preview_for_file, media_preview_plan_for_file,
        read_preview_bytes_for_file, text_preview_for_file, MediaPreviewPlan,
    },
    FileServiceError,
};

pub fn image_metadata_for_source_case(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    file_id: &str,
) -> Result<image_inspection::ImageAnalysisReport, FileServiceError> {
    let (global_id, source_conn) = open_source_for_file_id(case_conn, case_root, case_id, file_id)?;
    image_metadata_for_file(
        scoped_context(
            &source_conn,
            case_conn,
            case_root,
            catalog_scope(case_conn, case_root, case_id, &global_id.data_source_id)?,
        )?,
        &global_id.local_id.0,
    )
}

use super::shared::{catalog_scope, open_source_for_file_id, scoped_context};

pub fn text_preview_for_source_case(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    file_id: &str,
    max_bytes: Option<usize>,
) -> Result<domain::evidence_io::TextPreview, FileServiceError> {
    let (global_id, source_conn) = open_source_for_file_id(case_conn, case_root, case_id, file_id)?;
    text_preview_for_file(
        scoped_context(
            &source_conn,
            case_conn,
            case_root,
            catalog_scope(case_conn, case_root, case_id, &global_id.data_source_id)?,
        )?,
        &global_id.local_id.0,
        max_bytes,
    )
}

pub fn image_preview_for_source_case(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    file_id: &str,
) -> Result<domain::evidence_io::ImagePreview, FileServiceError> {
    let (global_id, source_conn) = open_source_for_file_id(case_conn, case_root, case_id, file_id)?;
    image_preview_for_file(
        scoped_context(
            &source_conn,
            case_conn,
            case_root,
            catalog_scope(case_conn, case_root, case_id, &global_id.data_source_id)?,
        )?,
        &global_id.local_id.0,
    )
}

/// Structured preview for document-like files (PDF, Office Open XML, SQLite).
pub fn document_preview_for_source_case(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    file_id: &str,
) -> Result<domain::evidence_io::DocumentPreview, FileServiceError> {
    let (global_id, source_conn) = open_source_for_file_id(case_conn, case_root, case_id, file_id)?;
    crate::file_service::viewer::document_preview_for_file(
        scoped_context(
            &source_conn,
            case_conn,
            case_root,
            catalog_scope(case_conn, case_root, case_id, &global_id.data_source_id)?,
        )?,
        &global_id.local_id.0,
    )
}

pub fn media_preview_plan_for_source_case(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    file_id: &str,
) -> Result<MediaPreviewPlan, FileServiceError> {
    let (global_id, source_conn) = open_source_for_file_id(case_conn, case_root, case_id, file_id)?;
    media_preview_plan_for_file(
        scoped_context(
            &source_conn,
            case_conn,
            case_root,
            catalog_scope(case_conn, case_root, case_id, &global_id.data_source_id)?,
        )?,
        &global_id.local_id.0,
    )
}

pub fn read_preview_bytes_for_source_case(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    file_id: &str,
    offset: u64,
    length: u32,
) -> Result<Vec<u8>, FileServiceError> {
    let (global_id, source_conn) = open_source_for_file_id(case_conn, case_root, case_id, file_id)?;
    read_preview_bytes_for_file(
        scoped_context(
            &source_conn,
            case_conn,
            case_root,
            catalog_scope(case_conn, case_root, case_id, &global_id.data_source_id)?,
        )?,
        &global_id.local_id.0,
        offset,
        length,
    )
}
