use domain::{
    evidence_io::{BoundFilePreview, MediaPreview},
    CaseId,
};

use crate::file_service::{FileServiceError, PreviewRuntimeRegistry};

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
