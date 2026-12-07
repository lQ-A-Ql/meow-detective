use crate::rpc::error as rpc_error;
use domain::{
    evidence_io::{BoundFileRange, FilePreviewKind, FileRangeRequest, OpenedFile},
    structure::SourceBinding,
};
use prost::Message;

use crate::{proto::meow::viewer::v1 as wire, CommandError};

pub fn invalid_request(message: impl Into<String>) -> CommandError {
    let mut error = CommandError::invalid_input(message);
    error.code = "EVIDENCE_RANGE_INVALID".into();
    error
}

pub fn open_request(
    request: wire::OpenFileHandleRequest,
) -> Result<(domain::evidence_lineage::EvidenceRef, Option<SourceBinding>), CommandError> {
    let file_ref = request
        .file_ref
        .as_ref()
        .ok_or_else(|| invalid_request("fileRef is required"))?;
    let file_ref = crate::evidence_reference::file_from_proto(file_ref)
        .map_err(|error| invalid_request(error.to_string()))?;
    let expected = request
        .expected_session_binding
        .as_ref()
        .map(crate::binding::from_proto)
        .transpose()
        .map_err(|error| invalid_request(error.to_string()))?;
    Ok((file_ref, expected))
}

pub fn range_request(request: wire::ReadFileRangeRequest) -> FileRangeRequest {
    FileRangeRequest {
        handle_id: request.handle_id,
        offset: request.offset,
        length: request.length,
    }
}

pub fn opened_response(result: Result<OpenedFile, CommandError>) -> Vec<u8> {
    use wire::open_file_handle_response::Result;
    let result = result.and_then(file_handle);
    wire::OpenFileHandleResponse {
        result: Some(match result {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(rpc_error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn range_response(result: Result<BoundFileRange, CommandError>) -> Vec<u8> {
    use wire::read_file_range_response::Result;
    wire::ReadFileRangeResponse {
        result: Some(match result {
            Ok(value) => Result::Value(wire::FileRange {
                offset: value.range.offset,
                data: value.range.raw_bytes,
                eof: value.range.eof,
                source_revision: Some(crate::binding::revision_to_proto(&value.source_revision)),
            }),
            Err(error) => Result::Error(rpc_error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn closed_response(result: Result<bool, CommandError>) -> Vec<u8> {
    use wire::close_file_handle_response::Result;
    wire::CloseFileHandleResponse {
        result: Some(match result {
            Ok(closed) => Result::Value(wire::CloseFileHandleResult { closed }),
            Err(error) => Result::Error(rpc_error(error)),
        }),
    }
    .encode_to_vec()
}

fn file_handle(value: OpenedFile) -> Result<wire::FileHandle, CommandError> {
    Ok(wire::FileHandle {
        handle_id: value.info.handle_id,
        size: value.info.size,
        mime: value.info.mime,
        preview_kind: value.info.preview_kind.map(|kind| match kind {
            FilePreviewKind::Image => wire::FilePreviewKind::Image as i32,
            FilePreviewKind::Video => wire::FilePreviewKind::Video as i32,
            FilePreviewKind::Audio => wire::FilePreviewKind::Audio as i32,
            FilePreviewKind::Document => wire::FilePreviewKind::Document as i32,
            FilePreviewKind::ImageMetadataOnly => wire::FilePreviewKind::ImageMetadataOnly as i32,
        }),
        binding: Some(
            crate::binding::to_proto(&value.binding)
                .map_err(|error| CommandError::internal(error.to_string()))?,
        ),
    })
}
