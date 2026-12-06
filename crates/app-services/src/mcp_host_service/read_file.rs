use domain::evidence_io::FileRangeRequest;
use sha2::{Digest, Sha256};

use super::{
    McpFileChunk, McpFileContent, McpFileReadEncoding, McpFileReadRequest, McpFileReadTarget,
    McpHostFileQueryContext, McpHostServiceError, MCP_FILE_READ_MAX_BYTES,
};
use crate::evidence::EvidenceService;

pub fn read_file(
    context: &McpHostFileQueryContext<'_>,
    request: McpFileReadRequest,
) -> Result<McpFileChunk, McpHostServiceError> {
    if request.length == 0 || request.length > MCP_FILE_READ_MAX_BYTES {
        return Err(McpHostServiceError::Invalid(
            "length must be between 1 and 65536".into(),
        ));
    }
    let identifier = match &request.target {
        McpFileReadTarget::FileId(value) | McpFileReadTarget::HandleId(value) => value,
    };
    if identifier.trim().is_empty() || identifier.len() > 256 {
        return Err(McpHostServiceError::Invalid(
            "file target is invalid".into(),
        ));
    }
    if matches!(&request.target, McpFileReadTarget::HandleId(_))
        && request.expected_binding.is_some()
    {
        return Err(McpHostServiceError::Invalid(
            "expectedBinding is only valid when opening a file".into(),
        ));
    }
    let query = &context.query;
    let evidence = EvidenceService::new(
        context.preview_runtime.clone(),
        context.bitlocker_runtime.clone(),
    );
    let (handle_id, binding) = match request.target {
        McpFileReadTarget::FileId(file_id) => {
            let opened = evidence
                .open(
                    query.connection,
                    query.case_root,
                    &query.case_meta.id,
                    &file_id,
                    request.expected_binding.as_ref(),
                )
                .map_err(McpHostServiceError::File)?;
            (opened.info.handle_id, Some(opened.binding))
        }
        McpFileReadTarget::HandleId(handle_id) => (handle_id, None),
    };
    let newly_opened = binding.is_some();
    let result = evidence
        .read(
            &query.case_meta.id,
            &FileRangeRequest {
                handle_id: handle_id.clone(),
                offset: request.offset,
                length: request.length,
            },
        )
        .map_err(McpHostServiceError::File)
        .and_then(|read| {
            file_chunk(
                handle_id.clone(),
                binding,
                read,
                request.length,
                request.encoding,
            )
        });
    if newly_opened && result.is_err() {
        let _ = evidence.close(&query.case_meta.id, &handle_id);
    }
    result
}

pub fn close_file(
    context: &McpHostFileQueryContext<'_>,
    handle_id: &str,
) -> Result<bool, McpHostServiceError> {
    if handle_id.trim().is_empty() || handle_id.len() > 256 {
        return Err(McpHostServiceError::Invalid("handleId is invalid".into()));
    }
    EvidenceService::new(
        context.preview_runtime.clone(),
        context.bitlocker_runtime.clone(),
    )
    .close(&context.query.case_meta.id, handle_id)
    .map_err(McpHostServiceError::File)
}

fn file_chunk(
    handle_id: String,
    binding: Option<domain::structure::SourceBinding>,
    read: domain::evidence_io::BoundFileRange,
    requested_length: u32,
    encoding: McpFileReadEncoding,
) -> Result<McpFileChunk, McpHostServiceError> {
    let bytes = read.range.raw_bytes;
    let expected_length = read
        .size
        .saturating_sub(read.range.offset)
        .min(u64::from(requested_length));
    if bytes.len() != expected_length as usize {
        return Err(McpHostServiceError::IncompleteRead);
    }
    let chunk_sha256 = Sha256::digest(&bytes).into();
    let next_offset = read.range.offset + bytes.len() as u64;
    Ok(McpFileChunk {
        file_id: read.file_id,
        handle_id,
        source_revision: read.source_revision,
        size: read.size,
        offset: read.range.offset,
        bytes_read: bytes.len() as u32,
        next_offset,
        eof: read.range.eof,
        content: encode_bytes(bytes, encoding)?,
        chunk_sha256,
        binding,
    })
}

fn encode_bytes(
    bytes: Vec<u8>,
    encoding: McpFileReadEncoding,
) -> Result<McpFileContent, McpHostServiceError> {
    match encoding {
        McpFileReadEncoding::Utf8 => String::from_utf8(bytes)
            .map(McpFileContent::Text)
            .map_err(|_| McpHostServiceError::InvalidUtf8),
        McpFileReadEncoding::Auto if !bytes.contains(&0) => match String::from_utf8(bytes) {
            Ok(text) => Ok(McpFileContent::Text(text)),
            Err(error) => Ok(McpFileContent::Bytes(error.into_bytes())),
        },
        McpFileReadEncoding::Auto | McpFileReadEncoding::Base64 => Ok(McpFileContent::Bytes(bytes)),
    }
}
