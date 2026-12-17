use domain::file_catalog as model;
use prost::Message;

use crate::{proto::meow::evidence::v1 as wire, CommandError};

fn invalid(message: impl Into<String>) -> CommandError {
    CommandError::invalid_input(message)
}

fn page_length(value: Option<u32>) -> Result<u32, CommandError> {
    let value = value.unwrap_or(500);
    if value == 0 || value > 500 {
        return Err(invalid("page length must be between 1 and 500"));
    }
    Ok(value)
}

fn sort_key(value: i32) -> Result<model::FileSortKey, CommandError> {
    match wire::FileSortKey::try_from(value) {
        Ok(wire::FileSortKey::Unspecified | wire::FileSortKey::Name) => {
            Ok(model::FileSortKey::Name)
        }
        Ok(wire::FileSortKey::Size) => Ok(model::FileSortKey::Size),
        Ok(wire::FileSortKey::ModifiedAt) => Ok(model::FileSortKey::ModifiedAt),
        Ok(wire::FileSortKey::Ext) => Ok(model::FileSortKey::Ext),
        Err(_) => Err(invalid("file sort key is invalid")),
    }
}

fn sort_direction(value: i32) -> Result<model::FileSortDirection, CommandError> {
    match wire::FileSortDirection::try_from(value) {
        Ok(wire::FileSortDirection::Unspecified | wire::FileSortDirection::Asc) => {
            Ok(model::FileSortDirection::Asc)
        }
        Ok(wire::FileSortDirection::Desc) => Ok(model::FileSortDirection::Desc),
        Err(_) => Err(invalid("file sort direction is invalid")),
    }
}

fn directory_ref(
    value: Option<wire::EvidenceRef>,
) -> Result<domain::evidence_lineage::EvidenceRef, CommandError> {
    let value = value.ok_or_else(|| invalid("directoryRef is required"))?;
    crate::evidence_reference::file_from_proto(&value).map_err(|error| invalid(error.to_string()))
}

pub fn rows_request(
    value: wire::GetFileRowsRequest,
) -> Result<model::FileDirectoryRowsRequest, CommandError> {
    Ok(model::FileDirectoryRowsRequest {
        directory_ref: directory_ref(value.directory_ref)?,
        options: model::FileRowsRequest {
            parent_id: None,
            offset: value.offset,
            limit: page_length(value.limit)?,
            show_hidden: value.show_hidden,
            sort_key: sort_key(value.sort_key)?,
            sort_direction: sort_direction(value.sort_direction)?,
        },
    })
}

pub fn children_request(
    value: wire::GetFileChildrenRequest,
) -> Result<model::FileChildrenRequest, CommandError> {
    Ok(model::FileChildrenRequest {
        directory_ref: directory_ref(value.directory_ref)?,
        offset: value.offset,
        limit: page_length(value.limit)?,
        show_hidden: value.show_hidden,
    })
}

pub fn jump_request(
    value: wire::GetFileJumpContextRequest,
) -> Result<model::FileJumpRequest, CommandError> {
    let file_ref = value
        .file_ref
        .ok_or_else(|| invalid("fileRef is required"))?;
    Ok(model::FileJumpRequest {
        file_ref: crate::evidence_reference::file_from_proto(&file_ref)
            .map_err(|error| invalid(error.to_string()))?,
        show_hidden: value.show_hidden,
        page_limit: page_length(value.page_limit)?,
        sort_key: sort_key(value.sort_key)?,
        sort_direction: sort_direction(value.sort_direction)?,
    })
}

pub fn extraction_request(
    value: wire::ExtractFileRequest,
) -> Result<model::FileExtractionRequest, CommandError> {
    if value.operation_id.is_empty()
        || value.operation_id.len() > 128
        || !value
            .operation_id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    {
        return Err(invalid("operationId is invalid"));
    }
    let file_ref = value
        .file_ref
        .ok_or_else(|| invalid("fileRef is required"))?;
    crate::commands::validate_export_destination_path(&value.destination_path).map_err(invalid)?;
    Ok(model::FileExtractionRequest {
        operation_id: value.operation_id,
        file_ref: crate::evidence_reference::file_from_proto(&file_ref)
            .map_err(|error| invalid(error.to_string()))?,
        destination_path: value.destination_path.into(),
        overwrite: value.overwrite,
    })
}

pub fn row(value: model::FileEntryRow) -> Result<wire::FileEntryRow, CommandError> {
    Ok(wire::FileEntryRow {
        id: value.id,
        parent_id: value.parent_id,
        path: value.path,
        name: value.name,
        entry_type: value.entry_type,
        size: value.size,
        ext: value.ext,
        deleted: value.deleted,
        hidden: value.hidden,
        system: value.system,
        read_only: value.read_only,
        archive: value.archive,
        unix_mode: value.unix_mode,
        encrypted: value.encrypted,
        created_at: value.created_at,
        modified_at: value.modified_at,
        accessed_at: value.accessed_at,
        changed_at: value.changed_at,
        hash_sha256: value.hash_sha256,
        evidence_ref: Some(
            crate::evidence_reference::to_proto(&value.evidence_ref)
                .map_err(|error| CommandError::internal(error.to_string()))?,
        ),
    })
}

pub fn node(value: model::FileTreeNode) -> Result<wire::FileTreeNode, CommandError> {
    Ok(wire::FileTreeNode {
        id: value.id,
        name: value.name,
        depth: value.depth,
        has_children: value.has_children,
        data_source_id: value.data_source_id,
        entry_type: value.entry_type,
        size: value.size,
        deleted: value.deleted,
        hidden: value.hidden,
        system: value.system,
        encrypted: value.encrypted,
        node_type: value.node_type,
        status: value.status,
        expanded: value.expanded,
        active: value.active,
        evidence_ref: Some(
            crate::evidence_reference::to_proto(&value.evidence_ref)
                .map_err(|error| CommandError::internal(error.to_string()))?,
        ),
    })
}

pub fn page(value: model::FileRowsPage) -> Result<wire::FileRowsPage, CommandError> {
    Ok(wire::FileRowsPage {
        rows: value.rows.into_iter().map(row).collect::<Result<_, _>>()?,
        total_count: value.total_count,
        offset: value.offset,
        limit: value.limit,
        truncated: value.truncated,
    })
}

pub fn metadata_response(result: Result<model::FileEntryRow, CommandError>) -> Vec<u8> {
    use wire::get_file_metadata_response::Result;
    wire::GetFileMetadataResponse {
        result: Some(match result.and_then(row) {
            Ok(value) => Result::Value(Box::new(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn tree_response(result: Result<Vec<model::FileTreeNode>, CommandError>) -> Vec<u8> {
    use wire::get_file_tree_response::Result;
    let result = result.and_then(|nodes| {
        Ok(wire::FileTree {
            nodes: nodes
                .into_iter()
                .map(node)
                .collect::<std::result::Result<_, _>>()?,
        })
    });
    wire::GetFileTreeResponse {
        result: Some(match result {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn rows_response(result: Result<model::FileRowsPage, CommandError>) -> Vec<u8> {
    use wire::get_file_rows_response::Result;
    wire::GetFileRowsResponse {
        result: Some(match result.and_then(page) {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn children_response(result: Result<model::FileChildrenPage, CommandError>) -> Vec<u8> {
    use wire::get_file_children_response::Result;
    wire::GetFileChildrenResponse {
        result: Some(match result.and_then(children_page) {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn children_page(
    value: model::FileChildrenPage,
) -> Result<wire::FileChildrenPage, CommandError> {
    Ok(wire::FileChildrenPage {
        children: value
            .children
            .into_iter()
            .map(node)
            .collect::<std::result::Result<_, _>>()?,
        total_count: value.total_count,
        offset: value.offset,
        limit: value.limit,
        truncated: value.truncated,
    })
}

pub fn jump_response(result: Result<model::FileJumpContext, CommandError>) -> Vec<u8> {
    use wire::get_file_jump_context_response::Result;
    wire::GetFileJumpContextResponse {
        result: Some(match result.and_then(jump) {
            Ok(value) => Result::Value(Box::new(value)),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn jump(value: model::FileJumpContext) -> Result<wire::FileJumpContext, CommandError> {
    Ok(wire::FileJumpContext {
        target: Some(row(value.target)?),
        directory: Some(row(value.directory)?),
        ancestor_directory_ids: value.ancestor_directory_ids,
        ancestor_nodes: value
            .ancestor_nodes
            .into_iter()
            .map(node)
            .collect::<std::result::Result<_, _>>()?,
        ancestors_complete: value.ancestors_complete,
        row_offset: value.row_offset,
        requires_show_hidden: value.requires_show_hidden,
    })
}

pub fn extraction(
    value: model::FileExtractionResult,
) -> Result<wire::FileExtractionResult, CommandError> {
    Ok(wire::FileExtractionResult {
        file_ref: Some(
            crate::evidence_reference::to_proto(&value.file_ref)
                .map_err(|error| CommandError::internal(error.to_string()))?,
        ),
        bytes_written: value.bytes_written,
        source_size: value.source_size,
        sha256: value.sha256,
        destination_file_name: value.destination_file_name,
        size_verified: value.size_verified,
        audit_persisted: value.audit_persisted,
        warning: value.warning,
    })
}

pub fn extraction_response(result: Result<model::FileExtractionResult, CommandError>) -> Vec<u8> {
    use wire::extract_file_response::Result;
    wire::ExtractFileResponse {
        result: Some(match result.and_then(extraction) {
            Ok(value) => Result::Value(value),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}
