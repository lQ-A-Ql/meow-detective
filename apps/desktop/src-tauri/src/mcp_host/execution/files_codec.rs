use app_services::evidence::EvidenceService;
use app_services::mcp_host_service::{
    close_file as close_evidence_file, read_file as read_evidence_file, McpFileChunk,
    McpFileContent, McpFileReadEncoding, McpFileReadRequest, McpFileReadTarget,
    McpHostFileQueryContext, McpHostServiceError, MCP_FILE_READ_MAX_BYTES,
};
use serde_json::Value;
use transport::proto::meow::mcp::v1 as wire;

use super::Invocation;

pub(super) fn execute(
    context: McpHostFileQueryContext<'_>,
    name: &str,
    arguments: &Value,
    invocation: &Invocation,
) -> Result<Value, McpHostServiceError> {
    match name {
        "forensics.read_file" => read_file(context, arguments, invocation),
        "forensics.close_file" => close_file(context, arguments),
        _ => Err(McpHostServiceError::InvalidInput),
    }
}

fn read_file(
    context: McpHostFileQueryContext<'_>,
    arguments: &Value,
    invocation: &Invocation,
) -> Result<Value, McpHostServiceError> {
    let request: wire::ReadFileRequest =
        transport::proto_json::from_value("meow.mcp.v1.ReadFileRequest", arguments.clone())
            .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?;
    let target = match request.target {
        Some(wire::read_file_request::Target::FileId(file_id)) => {
            McpFileReadTarget::FileId(file_id)
        }
        Some(wire::read_file_request::Target::HandleId(handle_id)) => {
            McpFileReadTarget::HandleId(handle_id)
        }
        None => return Err(McpHostServiceError::InvalidInput),
    };
    let expected_binding = request
        .expected_binding
        .as_ref()
        .map(transport::binding::from_proto)
        .transpose()
        .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?;
    let encoding = match request.encoding {
        None => McpFileReadEncoding::Auto,
        Some(value) => match wire::FileEncoding::try_from(value) {
            Ok(wire::FileEncoding::Auto) => McpFileReadEncoding::Auto,
            Ok(wire::FileEncoding::Utf8) => McpFileReadEncoding::Utf8,
            Ok(wire::FileEncoding::Base64) => McpFileReadEncoding::Base64,
            Ok(wire::FileEncoding::Unspecified) | Err(_) => {
                return Err(McpHostServiceError::Invalid(
                    "encoding must be auto, utf8, or base64".into(),
                ));
            }
        },
    };
    let chunk = read_evidence_file(
        &context,
        McpFileReadRequest {
            target,
            offset: request.offset,
            length: request.length.unwrap_or(MCP_FILE_READ_MAX_BYTES),
            encoding,
            expected_binding,
        },
    )?;
    if chunk.binding.is_some() {
        invocation
            .track_file_session(
                EvidenceService::new(
                    context.preview_runtime.clone(),
                    context.bitlocker_runtime.clone(),
                ),
                context.query.case_meta.id.clone(),
                chunk.handle_id.clone(),
            )
            .map_err(|error| McpHostServiceError::Invalid(error.message))?;
    }
    encode_file_chunk(chunk)
}

fn encode_file_chunk(chunk: McpFileChunk) -> Result<Value, McpHostServiceError> {
    let response = wire::FileChunk {
        file_id: chunk.file_id,
        handle_id: chunk.handle_id,
        source_revision: Some(transport::proto::meow::common::v1::SourceRevisionRef {
            case_id: chunk.source_revision.case_id,
            source_id: chunk.source_revision.source_id,
            revision: chunk.source_revision.revision,
        }),
        size: chunk.size,
        offset: chunk.offset,
        bytes_read: chunk.bytes_read,
        next_offset: chunk.next_offset,
        eof: chunk.eof,
        content: Some(match chunk.content {
            McpFileContent::Text(value) => wire::file_chunk::Content::Text(value),
            McpFileContent::Bytes(value) => wire::file_chunk::Content::Data(value),
        }),
        chunk_sha256: chunk.chunk_sha256.to_vec(),
        binding: chunk
            .binding
            .as_ref()
            .map(transport::binding::to_proto)
            .transpose()
            .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?,
    };
    Ok(transport::proto_json::to_value(
        "meow.mcp.v1.FileChunk",
        &response,
    )?)
}

fn close_file(
    context: McpHostFileQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let request: wire::CloseFileRequest =
        transport::proto_json::from_value("meow.mcp.v1.CloseFileRequest", arguments.clone())
            .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?;
    let closed = close_evidence_file(&context, &request.handle_id)?;
    let response = wire::CloseFileResponse { closed };
    Ok(transport::proto_json::to_value(
        "meow.mcp.v1.CloseFileResponse",
        &response,
    )?)
}
