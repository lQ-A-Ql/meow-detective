use std::{path::Path, sync::Arc};

use domain::evidence_io::{DocumentPreview, TextPreview};
use domain::evidence_io::{FileRange, FileRangeRequest};
use domain::{CaseId, DataSourceId};
use image_inspection::{ImageAnalysisReport, StegReport};

use crate::{
    bitlocker_runtime::BitLockerUnlockRegistry,
    file_service::{
        image_preview_for_file, read_file_range_for_case, text_preview_for_file,
        viewer::document_preview_for_file, viewer::image_metadata_for_file,
        viewer::image_steg_for_file, FileServiceError, SourceReadContext,
    },
};

use super::source_routing::open_source_for_file_id;

fn context<'a>(
    source_conn: &'a rusqlite::Connection,
    case_conn: &'a rusqlite::Connection,
    case_root: &'a Path,
    case_id: &'a CaseId,
    data_source_id: &'a DataSourceId,
    bitlocker_runtime: &Arc<BitLockerUnlockRegistry>,
) -> Result<SourceReadContext<'a>, FileServiceError> {
    let scope =
        super::source_routing::catalog_scope(case_conn, case_root, case_id, data_source_id)?;
    Ok(
        SourceReadContext::new_bound(source_conn, case_conn, case_root, scope)?
            .with_bitlocker_runtime(bitlocker_runtime.clone()),
    )
}

pub fn image_metadata_for_source_case_with_bitlocker(
    bitlocker_runtime: &Arc<BitLockerUnlockRegistry>,
    case_conn: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    file_id: &str,
) -> Result<ImageAnalysisReport, FileServiceError> {
    let (global_id, source_conn) = open_source_for_file_id(case_conn, case_root, case_id, file_id)?;
    image_metadata_for_file(
        context(
            &source_conn,
            case_conn,
            case_root,
            case_id,
            &global_id.data_source_id,
            bitlocker_runtime,
        )?,
        &global_id.local_id.0,
    )
}

pub fn image_steg_for_source_case_with_bitlocker(
    bitlocker_runtime: &Arc<BitLockerUnlockRegistry>,
    case_conn: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    file_id: &str,
) -> Result<StegReport, FileServiceError> {
    let (global_id, source_conn) = open_source_for_file_id(case_conn, case_root, case_id, file_id)?;
    image_steg_for_file(
        context(
            &source_conn,
            case_conn,
            case_root,
            case_id,
            &global_id.data_source_id,
            bitlocker_runtime,
        )?,
        &global_id.local_id.0,
    )
}

pub fn read_file_range_for_source_case_with_bitlocker(
    bitlocker_runtime: &Arc<BitLockerUnlockRegistry>,
    case_conn: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    request: &FileRangeRequest,
) -> Result<FileRange, FileServiceError> {
    let file_id = crate::file_service::viewer::file_id_from_handle(&request.handle_id)?;
    let (global_id, source_conn) = open_source_for_file_id(case_conn, case_root, case_id, file_id)?;
    let mut local_request = request.clone();
    local_request.handle_id = format!("file:{}", global_id.local_id.0);
    read_file_range_for_case(
        context(
            &source_conn,
            case_conn,
            case_root,
            case_id,
            &global_id.data_source_id,
            bitlocker_runtime,
        )?,
        &local_request,
    )
}

pub fn text_preview_for_source_case_with_bitlocker(
    bitlocker_runtime: &Arc<BitLockerUnlockRegistry>,
    case_conn: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    file_id: &str,
    max_bytes: Option<usize>,
) -> Result<TextPreview, FileServiceError> {
    let (global_id, source_conn) = open_source_for_file_id(case_conn, case_root, case_id, file_id)?;
    text_preview_for_file(
        context(
            &source_conn,
            case_conn,
            case_root,
            case_id,
            &global_id.data_source_id,
            bitlocker_runtime,
        )?,
        &global_id.local_id.0,
        max_bytes,
    )
}

pub fn image_preview_for_source_case_with_bitlocker(
    bitlocker_runtime: &Arc<BitLockerUnlockRegistry>,
    case_conn: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    file_id: &str,
) -> Result<domain::evidence_io::ImagePreview, FileServiceError> {
    let (global_id, source_conn) = open_source_for_file_id(case_conn, case_root, case_id, file_id)?;
    image_preview_for_file(
        context(
            &source_conn,
            case_conn,
            case_root,
            case_id,
            &global_id.data_source_id,
            bitlocker_runtime,
        )?,
        &global_id.local_id.0,
    )
}

pub fn document_preview_for_source_case_with_bitlocker(
    bitlocker_runtime: &Arc<BitLockerUnlockRegistry>,
    case_conn: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    file_id: &str,
) -> Result<DocumentPreview, FileServiceError> {
    let (global_id, source_conn) = open_source_for_file_id(case_conn, case_root, case_id, file_id)?;
    document_preview_for_file(
        context(
            &source_conn,
            case_conn,
            case_root,
            case_id,
            &global_id.data_source_id,
            bitlocker_runtime,
        )?,
        &global_id.local_id.0,
    )
}

pub fn media_preview_plan_for_source_case_with_bitlocker(
    bitlocker_runtime: &Arc<BitLockerUnlockRegistry>,
    case_conn: &rusqlite::Connection,
    case_root: &Path,
    case_id: &CaseId,
    file_id: &str,
) -> Result<crate::file_service::MediaPreviewPlan, FileServiceError> {
    let (global_id, source_conn) = open_source_for_file_id(case_conn, case_root, case_id, file_id)?;
    crate::file_service::media_preview_plan_for_file(
        context(
            &source_conn,
            case_conn,
            case_root,
            case_id,
            &global_id.data_source_id,
            bitlocker_runtime,
        )?,
        &global_id.local_id.0,
    )
}
