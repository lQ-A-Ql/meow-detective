use super::{McpFileExtractionRequest, McpHostServiceError};
use domain::CaseId;
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use rusqlite::Connection;
use std::path::{Component, Path, PathBuf};

pub fn resolve_export_destination(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    request: &McpFileExtractionRequest,
) -> Result<PathBuf, McpHostServiceError> {
    if request.destination_path.is_some() {
        return Err(McpHostServiceError::InvalidInput);
    }
    let (global, scope) = evidence_access::file_service::resolve_catalog_file_reference(
        case_conn,
        case_root,
        case_id,
        &request.file_ref,
    )
    .map_err(McpHostServiceError::File)?;
    if DataSourceRepo::new(case_conn)
        .case_id(&global.data_source_id)
        .map_err(|error| McpHostServiceError::Extraction(error.to_string()))?
        != *case_id
    {
        return Err(McpHostServiceError::NotFound);
    }
    let source_conn = source_kernel::source_db::open_ready_source_read_only_by_id(
        case_conn,
        case_root,
        case_id,
        &global.data_source_id,
    )
    .map_err(|error| McpHostServiceError::Extraction(error.to_string()))?;
    let entry = FileRepo::new(&source_conn.connection)
        .find_by_id(&global.local_id)
        .map_err(|error| McpHostServiceError::Extraction(error.to_string()))?
        .ok_or(McpHostServiceError::NotFound)?;
    let relative = request.relative_path.as_deref().unwrap_or(&entry.name);
    if relative.is_empty() || relative.len() > 32_767 || relative.contains('\0') {
        return Err(McpHostServiceError::InvalidInput);
    }
    let relative_path = Path::new(relative);
    if relative_path.is_absolute()
        || relative_path.components().any(|component| {
            matches!(
                component,
                Component::ParentDir | Component::RootDir | Component::Prefix(_)
            )
        })
    {
        return Err(McpHostServiceError::InvalidInput);
    }
    #[cfg(windows)]
    if relative.contains(':') {
        return Err(McpHostServiceError::InvalidInput);
    }
    let root = case_root
        .join("exports")
        .join("mcp")
        .join(&global.data_source_id.0);
    scope
        .validate_cached()
        .map_err(evidence_access::file_service::FileServiceError::from)
        .map_err(McpHostServiceError::File)?;
    let destination = evidence_access::file_service::prepare_case_managed_export_destination(
        case_conn,
        case_root,
        case_id,
        &root.join(relative_path),
    )
    .map_err(|error| McpHostServiceError::Extraction(error.to_string()))?;
    let canonical_root = std::fs::canonicalize(&root)
        .map_err(|error| McpHostServiceError::Extraction(error.to_string()))?;
    let parent = destination
        .parent()
        .ok_or(McpHostServiceError::InvalidInput)?;
    let canonical_parent = std::fs::canonicalize(parent)
        .map_err(|error| McpHostServiceError::Extraction(error.to_string()))?;
    if !canonical_parent.starts_with(&canonical_root) {
        return Err(McpHostServiceError::InvalidInput);
    }
    Ok(destination)
}
