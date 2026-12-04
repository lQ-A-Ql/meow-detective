use super::McpHostServiceError;
use domain::{CaseId, FileEntryId};
use persistence_source::repositories::file_repo::FileRepo;
use persistence_sqlite::repositories::datasource_repo::DataSourceRepo;
use rusqlite::Connection;
use std::path::{Component, Path, PathBuf};
use transport::dto::mcp_host::McpHostExtractFileRequestDto;

pub fn resolve_export_destination(
    case_conn: &Connection,
    case_root: &Path,
    case_id: &CaseId,
    arguments: &serde_json::Value,
) -> Result<PathBuf, McpHostServiceError> {
    let request: McpHostExtractFileRequestDto = serde_json::from_value(arguments.clone())?;
    if request.destination_path.is_some() {
        return Err(McpHostServiceError::InvalidInput);
    }
    let global = crate::source_db::GlobalFileId::parse(&FileEntryId(request.file_id))
        .map_err(|_| McpHostServiceError::InvalidInput)?;
    let source = DataSourceRepo::new(case_conn)
        .find_by_case(case_id)
        .map_err(|error| McpHostServiceError::Extraction(error.to_string()))?
        .into_iter()
        .find(|source| source.id == global.data_source_id)
        .ok_or(McpHostServiceError::NotFound)?;
    let source_conn = crate::source_db::open_ready_source_read_only_by_id(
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
    let source_parent = source
        .source_path
        .parent()
        .ok_or(McpHostServiceError::InvalidInput)?;
    let root = source_parent
        .join("Meow_Detective_Exports")
        .join(&global.data_source_id.0);
    std::fs::create_dir_all(&root)
        .map_err(|error| McpHostServiceError::Extraction(error.to_string()))?;
    let canonical_root = std::fs::canonicalize(&root)
        .map_err(|error| McpHostServiceError::Extraction(error.to_string()))?;
    let destination = root.join(relative_path);
    let parent = destination
        .parent()
        .ok_or(McpHostServiceError::InvalidInput)?;
    std::fs::create_dir_all(parent)
        .map_err(|error| McpHostServiceError::Extraction(error.to_string()))?;
    let canonical_parent = std::fs::canonicalize(parent)
        .map_err(|error| McpHostServiceError::Extraction(error.to_string()))?;
    if !canonical_parent.starts_with(&canonical_root) {
        return Err(McpHostServiceError::InvalidInput);
    }
    Ok(destination)
}
