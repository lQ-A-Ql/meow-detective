use domain::evidence_io::{BoundFileRange, FileRange, FileRangeRequest};
use domain::CaseId;

use crate::file_service::{FileServiceError, PreviewRuntimeRegistry};

pub fn read_preview_session_range_for_case(
    registry: &PreviewRuntimeRegistry,
    case_id: &CaseId,
    request: &FileRangeRequest,
) -> Result<FileRange, FileServiceError> {
    let mut request = request.clone();
    request.validate()?;
    let session = registry.get_session(&case_id.0, &request.handle_id)?;
    read_session_range(&session, request.offset, request.length)
}

pub fn read_bound_preview_session_range_for_case(
    registry: &PreviewRuntimeRegistry,
    case_id: &CaseId,
    request: &FileRangeRequest,
) -> Result<BoundFileRange, FileServiceError> {
    let mut request = request.clone();
    request.validate()?;
    let session = registry.get_session(&case_id.0, &request.handle_id)?;
    let source_revision = session.source_revision()?;
    let range = read_session_range(&session, request.offset, request.length)?;
    Ok(BoundFileRange {
        range,
        source_revision,
        file_id: session.global_file_id().to_owned(),
        size: session.size(),
    })
}

fn read_session_range(
    session: &crate::file_service::preview_runtime::PreviewSession,
    offset: u64,
    length: u32,
) -> Result<FileRange, FileServiceError> {
    if offset >= session.size() {
        session.validate_read_scope()?;
        return Ok(empty_viewer_range(offset));
    }
    let bytes = session.read_range(offset, length as usize)?;
    Ok(viewer_range_bytes(session, offset, bytes))
}

fn empty_viewer_range(offset: u64) -> FileRange {
    FileRange {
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
) -> FileRange {
    FileRange {
        offset,
        bytes_read: bytes.len() as u32,
        eof: offset.saturating_add(bytes.len() as u64) >= session.size(),
        raw_bytes: bytes,
    }
}

pub fn read_preview_session_bytes_for_case(
    registry: &PreviewRuntimeRegistry,
    case_id: &CaseId,
    handle_id: &str,
    offset: u64,
    length: u32,
) -> Result<Vec<u8>, FileServiceError> {
    let request = FileRangeRequest {
        handle_id: handle_id.to_string(),
        offset,
        length,
    };
    let response = read_preview_session_range_for_case(registry, case_id, &request)?;
    Ok(response.raw_bytes)
}
