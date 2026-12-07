use image_inspection::{analyze, StegFormat, StegLimits, StegReport, StegStatus};

use super::preview_bytes::read_inline_preview_bytes_for_file;
use super::{open_file_handle_real, PreviewReadContext};
use crate::file_service::FileServiceError;

pub fn image_steg_for_file<C>(mut context: C, file_id: &str) -> Result<StegReport, FileServiceError>
where
    C: PreviewReadContext,
{
    let handle = open_file_handle_real(&mut context, file_id)?;
    let Some(format) = handle
        .mime
        .as_deref()
        .filter(|_| handle.preview_kind.is_some())
        .and_then(StegFormat::from_magic_mime)
    else {
        return Ok(StegReport::failed(
            StegStatus::Unsupported,
            None,
            None,
            "image.format",
        ));
    };
    let limits = StegLimits::default();
    if handle.size > limits.max_input_bytes {
        return Ok(StegReport::failed(
            StegStatus::Oversized,
            Some(format),
            None,
            "limit.bytes",
        ));
    }
    let bytes = read_inline_preview_bytes_for_file(&mut context, file_id, handle.size)?;
    Ok(analyze(&bytes, format, &limits))
}
