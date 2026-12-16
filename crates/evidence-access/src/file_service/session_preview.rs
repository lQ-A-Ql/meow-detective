use std::{path::Path, sync::Arc};

use domain::{
    evidence_io::{BoundFilePreview, DocumentPreview, ImagePreview, MediaPreview, TextPreview},
    image_inspection::{ImageAnalysisReport, StegReport},
    CaseId,
};
use fs_ntfs::NtfsTechnicalFile;
use persistence_source::control::GlobalFileId;
use persistence_sqlite::CaseReadAccess;

use crate::{
    bitlocker_runtime::BitLockerUnlockRegistry,
    file_service::{viewer, FileServiceError, PreviewRuntimeRegistry, SourceReadContext},
};

fn with_session_file<T>(
    registry: &PreviewRuntimeRegistry,
    bitlocker: &Arc<BitLockerUnlockRegistry>,
    connection: &(impl CaseReadAccess + ?Sized),
    root: &Path,
    case_id: &CaseId,
    handle_id: &str,
    read: impl FnOnce(SourceReadContext<'_>, &GlobalFileId) -> Result<T, FileServiceError>,
) -> Result<BoundFilePreview<T>, FileServiceError> {
    let session = registry.get_session(&case_id.0, handle_id)?;
    let scope = session.read_scope()?;
    scope.validate_cached()?;
    let global = GlobalFileId::parse(&domain::FileEntryId(session.global_file_id().to_owned()))?;
    let source = source_kernel::source_db::SourceConnectionManager::new(root.to_owned())
        .open_ready_read_only(connection, case_id, &global.data_source_id)?;
    let context = SourceReadContext::new_bound(&source, connection, root, scope)?
        .with_bitlocker_runtime(bitlocker.clone())
        .for_bounded_read();
    let value = read(context, &global)?;
    session.validate_read_scope()?;
    Ok(BoundFilePreview {
        value,
        binding: session.binding(None)?,
    })
}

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

pub fn media_preview_for_session(
    registry: &PreviewRuntimeRegistry,
    case_id: &CaseId,
    handle_id: &str,
) -> Result<BoundFilePreview<MediaPreview>, FileServiceError> {
    let session = registry.get_session(&case_id.0, handle_id)?;
    let mime = session
        .mime()
        .ok_or_else(|| FileServiceError::invalid_input("Media type is missing"))?;
    if !mime.starts_with("video/") && !mime.starts_with("audio/") {
        return Err(FileServiceError::invalid_input("Not a media file"));
    }
    Ok(BoundFilePreview {
        value: MediaPreview {
            handle_id: handle_id.to_owned(),
            mime_type: mime.to_owned(),
            size: session.size(),
        },
        binding: session.binding(None)?,
    })
}

pub fn ntfs_for_session(
    registry: &PreviewRuntimeRegistry,
    bitlocker: &Arc<BitLockerUnlockRegistry>,
    connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
    root: &std::path::Path,
    case_id: &CaseId,
    handle_id: &str,
) -> Result<BoundFilePreview<NtfsTechnicalFile>, FileServiceError> {
    with_session_file(
        registry,
        bitlocker,
        connection,
        root,
        case_id,
        handle_id,
        |context, global| {
            crate::file_service::metadata::source_routing::inspect_ntfs_for_context(
                context,
                &global.local_id.0,
            )
        },
    )
}
