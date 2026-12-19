use domain::file_catalog::FileRowsRequest;
use domain::file_catalog::{FileEntryRow, FileRowsPage};
use domain::DataSourceId;

use super::{McpHostQueryContext, McpHostServiceError};

pub fn list_files(
    context: &McpHostQueryContext<'_>,
    source_id: &str,
    request: &FileRowsRequest,
) -> Result<FileRowsPage, McpHostServiceError> {
    if source_id.trim().is_empty() || request.limit == 0 || request.limit > 200 {
        return Err(McpHostServiceError::InvalidInput);
    }
    let request = FileRowsRequest {
        parent_id: request.parent_id.clone(),
        offset: request.offset,
        limit: request.limit,
        show_hidden: true,
        ..Default::default()
    };
    context
        .operations
        .source_rows(
            context.file_case(),
            &DataSourceId(source_id.into()),
            &request,
        )
        .map_err(McpHostServiceError::File)
}

pub fn file_metadata(
    context: &McpHostQueryContext<'_>,
    file_ref: &domain::evidence_lineage::EvidenceRef,
) -> Result<FileEntryRow, McpHostServiceError> {
    context
        .operations
        .file_metadata(context.file_case(), file_ref)
        .map_err(McpHostServiceError::File)
}
