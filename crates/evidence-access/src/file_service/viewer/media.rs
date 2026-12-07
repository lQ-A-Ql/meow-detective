use domain::evidence_io::FilePreviewKind;

use crate::file_service::FileServiceError;

use super::{open_file_handle_real, PreviewReadContext};

#[derive(Debug, Clone)]
pub enum MediaPreviewPlan {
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
    Ok(MediaPreviewPlan::Protocol {
        mime_type: mime,
        size: handle.size,
        can_read_ranges: true,
    })
}
