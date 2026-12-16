use super::{McpFileExtractionRequest, McpHostServiceError};
use domain::CaseId;
use persistence_sqlite::CaseReadAccess;
use std::path::{Path, PathBuf};

pub fn resolve_export_destination(
    case_conn: &(impl CaseReadAccess + ?Sized),
    case_root: &Path,
    case_id: &CaseId,
    request: &McpFileExtractionRequest,
) -> Result<PathBuf, McpHostServiceError> {
    if request.destination_path.is_some() {
        return Err(McpHostServiceError::InvalidInput);
    }
    app_services::evidence::resolve_managed_export_destination(
        case_conn,
        case_root,
        case_id,
        &request.file_ref,
        "mcp",
        request.relative_path.as_deref(),
    )
    .map_err(McpHostServiceError::File)
}
