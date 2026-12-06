use base64::Engine;
use domain::evidence_io::FilePreviewKind;
use transport::dto::{MediaPreviewModeDto, MediaUrlDto};

use crate::file_service::FileServiceError;

use super::{
    open_file_handle_real, preview_bytes::read_inline_preview_bytes_for_file, PreviewReadContext,
};

#[derive(Debug, Clone)]
pub enum MediaPreviewPlan {
    Inline(MediaUrlDto),
    Protocol {
        mime_type: String,
        size: u64,
        can_read_ranges: bool,
    },
}

pub fn media_preview_plan_for_file<C>(
    mut context: C,
    file_id: &str,
) -> Result<MediaPreviewPlan, FileServiceError>
where
    C: PreviewReadContext,
{
    let handle = open_file_handle_real(&mut context, file_id)?;
    if !matches!(
        handle.preview_kind,
        Some(FilePreviewKind::Video | FilePreviewKind::Audio)
    ) {
        return Err(FileServiceError::invalid_input("Not a media file"));
    }
    let mime = handle
        .mime
        .clone()
        .unwrap_or_else(|| "application/octet-stream".to_string());
    if handle.size > infrastructure::constants::MAX_INLINE_MEDIA_PREVIEW_BYTES {
        return Ok(MediaPreviewPlan::Protocol {
            mime_type: mime,
            size: handle.size,
            can_read_ranges: true,
        });
    }

    let content_bytes = read_inline_preview_bytes_for_file(&mut context, file_id, handle.size)?;
    let base64 = base64::engine::general_purpose::STANDARD.encode(&content_bytes);
    Ok(MediaPreviewPlan::Inline(MediaUrlDto {
        mode: MediaPreviewModeDto::Inline,
        url: Some(format!("data:{};base64,{}", mime, base64)),
        handle_id: Some(handle.handle_id),
        mime_type: mime,
        size: handle.size,
        can_read_ranges: true,
    }))
}
