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
    evidence_access::file_service::list_file_entries_page_for_case(
        context.connection,
        context.case_root,
        &context.case_meta.id,
        &DataSourceId(source_id.into()),
        request.parent_id.as_deref(),
        request.offset,
        request.limit,
    )
    .map_err(McpHostServiceError::File)
}

pub fn file_metadata(
    context: &McpHostQueryContext<'_>,
    file_id: &str,
) -> Result<FileEntryRow, McpHostServiceError> {
    evidence_access::file_service::get_file_metadata_for_case(
        context.connection,
        context.case_root,
        &context.case_meta.id,
        file_id,
    )
    .map_err(McpHostServiceError::File)
}
