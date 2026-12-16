use std::{path::Path, sync::Arc};

use domain::evidence_io::{DocumentPreview, TextPreview};
use domain::image_inspection::{ImageAnalysisReport, StegReport};
use domain::{
    evidence_io::{BoundFilePreview, ImagePreview},
    CaseId,
};
use persistence_sqlite::CaseReadAccess;

use super::context::with_session_file;
use crate::{
    bitlocker_runtime::BitLockerUnlockRegistry,
    file_service::{viewer, FileServiceError, PreviewRuntimeRegistry},
};

pub fn text_preview_for_session(
    registry: &PreviewRuntimeRegistry,
    bitlocker: &Arc<BitLockerUnlockRegistry>,
    connection: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case_id: &CaseId,
    handle_id: &str,
    max_bytes: Option<usize>,
) -> Result<BoundFilePreview<TextPreview>, FileServiceError> {
    with_session_file(
        registry,
        bitlocker,
        connection,
        root,
        case_id,
        handle_id,
        |context, global| viewer::text_preview_for_file(context, &global.local_id.0, max_bytes),
    )
}

pub fn image_preview_for_session(
    registry: &PreviewRuntimeRegistry,
    bitlocker: &Arc<BitLockerUnlockRegistry>,
    connection: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case_id: &CaseId,
    handle_id: &str,
) -> Result<BoundFilePreview<ImagePreview>, FileServiceError> {
    with_session_file(
        registry,
        bitlocker,
        connection,
        root,
        case_id,
        handle_id,
        |context, global| viewer::image_preview_for_file(context, &global.local_id.0),
    )
}

pub fn document_preview_for_session(
    registry: &PreviewRuntimeRegistry,
    bitlocker: &Arc<BitLockerUnlockRegistry>,
    connection: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case_id: &CaseId,
    handle_id: &str,
) -> Result<BoundFilePreview<DocumentPreview>, FileServiceError> {
    with_session_file(
        registry,
        bitlocker,
        connection,
        root,
        case_id,
        handle_id,
        |context, global| viewer::document_preview_for_file(context, &global.local_id.0),
    )
}

pub fn image_metadata_for_session(
    registry: &PreviewRuntimeRegistry,
    bitlocker: &Arc<BitLockerUnlockRegistry>,
    connection: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case_id: &CaseId,
    handle_id: &str,
) -> Result<BoundFilePreview<ImageAnalysisReport>, FileServiceError> {
    with_session_file(
        registry,
        bitlocker,
        connection,
        root,
        case_id,
        handle_id,
        |context, global| viewer::image_metadata_for_file(context, &global.local_id.0),
    )
}

pub fn image_steg_for_session(
    registry: &PreviewRuntimeRegistry,
    bitlocker: &Arc<BitLockerUnlockRegistry>,
    connection: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case_id: &CaseId,
    handle_id: &str,
) -> Result<BoundFilePreview<StegReport>, FileServiceError> {
    with_session_file(
        registry,
        bitlocker,
        connection,
        root,
        case_id,
        handle_id,
        |context, global| viewer::image_steg_for_file(context, &global.local_id.0),
    )
}
