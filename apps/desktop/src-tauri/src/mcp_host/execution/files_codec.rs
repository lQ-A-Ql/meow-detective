use app_services::evidence::EvidenceService;
use mcp_adapter::{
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
        "forensics.analyze_image_steg" => {
            let request: wire::AnalyzeImageStegRequest = transport::proto_json::from_value(
                "meow.mcp.v1.AnalyzeImageStegRequest",
                arguments.clone(),
            )
            .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?;
            let file_ref = request.file_ref.ok_or(McpHostServiceError::InvalidInput)?;
            let file_ref = transport::evidence_reference::file_from_proto(&file_ref)
                .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?;
            let report = mcp_adapter::analyze_image_steg(&context, &file_ref)?;
            let wire_report = transport::preview::steg::bound_report(report)
                .map_err(|error| McpHostServiceError::Invalid(error.message))?;
            Ok(transport::proto_json::to_value(
                "meow.preview.steg.v1.ImageSteg",
                &wire_report,
            )?)
        }
        "forensics.read_file" => read_file(context, arguments, invocation),
        "forensics.close_file" => close_file(context, arguments),
        "forensics.list_files" => {
            let request: wire::HostListFilesRequest = transport::proto_json::from_value(
                "meow.mcp.v1.HostListFilesRequest",
                arguments.clone(),
            )
            .map_err(|_| McpHostServiceError::InvalidInput)?;
            let page = mcp_adapter::list_files(
                &context.query,
                &request.data_source_id,
                &domain::file_catalog::FileRowsRequest {
                    parent_id: request.parent_id,
                    offset: request.offset.unwrap_or(0),
                    limit: request.limit.unwrap_or(100),
                    ..Default::default()
                },
            )?;
            let response = transport::catalog::page(page)
                .map_err(|error| McpHostServiceError::Invalid(error.message))?;
            Ok(transport::proto_json::to_value(
                "meow.evidence.v1.FileRowsPage",
                &response,
            )?)
        }
        "forensics.get_file_metadata" => {
            let request: transport::proto::meow::evidence::v1::GetFileMetadataRequest =
                transport::proto_json::from_value(
                    "meow.evidence.v1.GetFileMetadataRequest",
                    arguments.clone(),
                )
                .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?;
            let file_ref = request.file_ref.ok_or(McpHostServiceError::InvalidInput)?;
            let file_ref = transport::evidence_reference::file_from_proto(&file_ref)
                .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?;
            let row = mcp_adapter::file_metadata(&context.query, &file_ref)?;
            let response = transport::catalog::row(row)
                .map_err(|error| McpHostServiceError::Invalid(error.message))?;
            Ok(transport::proto_json::to_value(
                "meow.evidence.v1.FileEntryRow",
                &response,
            )?)
        }
        _ => Err(McpHostServiceError::InvalidInput),
    }
}

pub(super) fn extraction_request(
    arguments: &Value,
) -> Result<mcp_adapter::McpFileExtractionRequest, McpHostServiceError> {
    let request: wire::ExtractEvidenceFileRequest = transport::proto_json::from_value(
        "meow.mcp.v1.ExtractEvidenceFileRequest",
        arguments.clone(),
    )
    .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?;
    let file_ref = request.file_ref.ok_or(McpHostServiceError::InvalidInput)?;
    Ok(mcp_adapter::McpFileExtractionRequest {
        file_ref: transport::evidence_reference::file_from_proto(&file_ref)
            .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?,
        destination_path: request.destination_path.map(Into::into),
        relative_path: request.relative_path,
        overwrite: request.overwrite,
    })
}

pub(super) fn extract_file(
    operations: &dyn mcp_adapter::FileOperations,
    runtime: mcp_adapter::FileRuntime<'_>,
    case: &mcp_adapter::FileWriteCase<'_>,
    managed: bool,
    request: &mcp_adapter::McpFileExtractionRequest,
) -> Result<Value, McpHostServiceError> {
    let result = mcp_adapter::extract_file(operations, runtime, case, managed, request)?;
    let extraction = transport::catalog::extraction(result)
        .map_err(|error| McpHostServiceError::Invalid(error.message))?;
    Ok(transport::proto_json::to_value(
        "meow.evidence.v1.FileExtractionResult",
        &extraction,
    )?)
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
        Some(wire::read_file_request::Target::FileRef(file_ref)) => McpFileReadTarget::FileRef(
            transport::evidence_reference::file_from_proto(&file_ref)
                .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?,
        ),
        Some(wire::read_file_request::Target::HandleId(handle_id)) => {
            McpFileReadTarget::HandleId(handle_id)
        }
        None => return Err(McpHostServiceError::InvalidInput),
    };
    let expected_session_binding = request
        .expected_session_binding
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
            expected_session_binding,
        },
    )?;
    if chunk.binding.is_some() {
        invocation
            .track_file_session(
                EvidenceService::new(
                    context.preview_runtime.clone(),
                    context.bitlocker_runtime.clone(),
                ),
                context.query.case_meta().id.clone(),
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
