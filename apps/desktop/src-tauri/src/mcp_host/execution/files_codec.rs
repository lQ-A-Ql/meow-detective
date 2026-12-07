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
        "forensics.list_files" => {
            let request = serde_json::from_value(arguments.clone())
                .map_err(|_| McpHostServiceError::InvalidInput)?;
            let page = app_services::mcp_host_service::list_files(&context.query, &request)?;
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
            let row =
                app_services::mcp_host_service::file_metadata(&context.query, &request.file_id)?;
            let response = transport::catalog::row(row)
                .map_err(|error| McpHostServiceError::Invalid(error.message))?;
            Ok(transport::proto_json::to_value(
                "meow.evidence.v1.FileEntryRow",
                &response,
            )?)
        }
        "forensics.get_file_classification_board" => {
            let request: transport::commands::ClassifyFilesRequest =
                serde_json::from_value(arguments.clone())
                    .map_err(|_| McpHostServiceError::InvalidInput)?;
            request.validate().map_err(McpHostServiceError::Invalid)?;
            if request
                .sample_size
                .is_some_and(|value| value == 0 || value > 5000)
            {
                return Err(McpHostServiceError::InvalidInput);
            }
            let runtime =
                app_services::analysis_service::AnalysisSourceReadRuntime::with_bitlocker_runtime(
                    context.bitlocker_runtime.clone(),
                );
            let board = app_services::analysis_service::get_file_classification_board(
                context.query.connection,
                context.query.case_root,
                &context.query.case_meta.id,
                &domain::DataSourceId(request.data_source_id),
                request.sample_size.unwrap_or(300),
                &runtime,
            )
            .map_err(McpHostServiceError::Analysis)?;
            let response = transport::classification::board(board)
                .map_err(|error| McpHostServiceError::Invalid(error.message))?;
            Ok(transport::proto_json::to_value(
                "meow.analysis.classification.v1.FileClassificationBoard",
                &response,
            )?)
        }
        _ => Err(McpHostServiceError::InvalidInput),
    }
}

pub(super) fn extraction_request(
    arguments: &Value,
) -> Result<app_services::mcp_host_service::McpFileExtractionRequest, McpHostServiceError> {
    let request: wire::ExtractEvidenceFileRequest = transport::proto_json::from_value(
        "meow.mcp.v1.ExtractEvidenceFileRequest",
        arguments.clone(),
    )
    .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?;
    let file_ref = request.file_ref.ok_or(McpHostServiceError::InvalidInput)?;
    Ok(app_services::mcp_host_service::McpFileExtractionRequest {
        file_ref: transport::evidence_reference::file_from_proto(&file_ref)
            .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?,
        destination_path: request.destination_path.map(Into::into),
        relative_path: request.relative_path,
        overwrite: request.overwrite,
    })
}

pub(super) fn extract_file(
    context: McpHostFileQueryContext<'_>,
    request: &app_services::mcp_host_service::McpFileExtractionRequest,
) -> Result<Value, McpHostServiceError> {
    let result = app_services::mcp_host_service::extract_file(&context, request)?;
    Ok(transport::proto_json::to_value(
        "meow.evidence.v1.FileExtractionResult",
        &transport::catalog::extraction(result),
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
