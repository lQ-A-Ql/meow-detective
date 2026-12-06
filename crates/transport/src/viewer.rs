use domain::{
    evidence_io::{BoundFileRange, FilePreviewKind, FileRangeRequest, OpenedFile},
    structure::SourceBinding,
};
use prost::Message;

use crate::{
    proto::meow::{common::v1 as common, viewer::v1 as wire},
    CommandError,
};

pub fn invalid_request(message: impl Into<String>) -> CommandError {
    let mut error = CommandError::invalid_input(message);
    error.code = "EVIDENCE_RANGE_INVALID".into();
    error
}

pub fn open_request(
    request: wire::OpenFileHandleRequest,
) -> Result<(String, Option<SourceBinding>), CommandError> {
    if request.file_id.trim().is_empty() {
        return Err(invalid_request("fileId is required"));
    }
    let expected = request
        .expected_binding
        .as_ref()
        .map(crate::binding::from_proto)
        .transpose()
        .map_err(|error| invalid_request(error.to_string()))?;
    Ok((request.file_id, expected))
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

fn rpc_error(error: CommandError) -> common::RpcError {
    let category = match error.category.as_str() {
        "validation" => common::ErrorCategory::Validation,
        "unsupported" => common::ErrorCategory::Unsupported,
        "io" => common::ErrorCategory::Io,
        "parser" => common::ErrorCategory::Parser,
        "security" => common::ErrorCategory::Security,
        "external" => common::ErrorCategory::External,
        "timeout" => common::ErrorCategory::Timeout,
        "cancelled" => common::ErrorCategory::Cancelled,
        _ => common::ErrorCategory::Internal,
    };
    common::RpcError {
        category: category as i32,
        code: error.code,
        message: error.message,
        retryable: error.recoverable == Some(true),
    }
}
