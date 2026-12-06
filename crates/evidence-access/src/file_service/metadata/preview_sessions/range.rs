use base64::Engine;
use domain::CaseId;
use transport::dto::{
    MediaRangeRequestDto, MediaRangeResponseDto, ViewerRangeRequestDto, ViewerRangeResponseDto,
};

use crate::file_service::{FileServiceError, PreviewRuntimeRegistry};

pub fn read_preview_session_range_for_case(
    registry: &PreviewRuntimeRegistry,
    case_id: &CaseId,
    request: &ViewerRangeRequestDto,
) -> Result<ViewerRangeResponseDto, FileServiceError> {
    let mut request = request.clone();
    request.validate().map_err(FileServiceError::InvalidInput)?;
    let session = registry.get_session(&case_id.0, &request.handle_id)?;
    if request.offset >= session.size() {
        session.validate_read_scope()?;
        return Ok(empty_viewer_range(request.offset));
    }
    let length = (request.length as usize).min(infrastructure::constants::MAX_RANGE_LENGTH);
    let bytes = session.read_range(request.offset, length)?;
    Ok(viewer_range_bytes(&session, request.offset, bytes))
}

fn empty_viewer_range(offset: u64) -> ViewerRangeResponseDto {
    ViewerRangeResponseDto {
        offset,
        bytes_read: 0,
        eof: true,
        raw_bytes: Vec::new(),
    }
}

fn viewer_range_bytes(
    session: &crate::file_service::preview_runtime::PreviewSession,
    offset: u64,
    bytes: Vec<u8>,
) -> ViewerRangeResponseDto {
    ViewerRangeResponseDto {
        offset,
        bytes_read: bytes.len() as u32,
        eof: offset.saturating_add(bytes.len() as u64) >= session.size(),
        raw_bytes: bytes,
    }
}

pub fn read_preview_session_media_range_for_case(
    registry: &PreviewRuntimeRegistry,
    case_id: &CaseId,
    request: &MediaRangeRequestDto,
) -> Result<MediaRangeResponseDto, FileServiceError> {
    let session = registry.get_session(&case_id.0, &request.handle_id)?;
    if request.offset >= session.size() {
        session.validate_read_scope()?;
        return Ok(MediaRangeResponseDto {
            offset: request.offset,
            bytes_base64: String::new(),
            bytes_read: 0,
            eof: true,
        });
    }
    let readable_len = request
        .length
        .min(transport::dto::MAX_VIEWER_RANGE_LENGTH)
        .min((session.size() - request.offset).min(u32::MAX as u64) as u32);
    let range_request = ViewerRangeRequestDto {
        handle_id: request.handle_id.clone(),
        offset: request.offset,
        length: readable_len,
    };
    let response = read_preview_session_range_for_case(registry, case_id, &range_request)?;
    let bytes = response.raw_bytes;
    let bytes_read = bytes.len();
    Ok(MediaRangeResponseDto {
        offset: request.offset,
        bytes_base64: base64::engine::general_purpose::STANDARD.encode(bytes),
        bytes_read: bytes_read as u32,
        eof: request.offset.saturating_add(bytes_read as u64) >= session.size(),
    })
}

pub fn read_preview_session_bytes_for_case(
    registry: &PreviewRuntimeRegistry,
    case_id: &CaseId,
    handle_id: &str,
    offset: u64,
    length: u32,
) -> Result<Vec<u8>, FileServiceError> {
    let request = ViewerRangeRequestDto {
        handle_id: handle_id.to_string(),
        offset,
        length,
    };
    let response = read_preview_session_range_for_case(registry, case_id, &request)?;
    Ok(response.raw_bytes)
}
