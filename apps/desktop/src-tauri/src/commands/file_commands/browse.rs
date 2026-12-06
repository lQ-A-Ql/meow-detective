use app_services::evidence::{children, jump, rows, tree, EvidenceContext};
use tauri::State;
use transport::{
    commands::{
        GetFileChildrenRequest, GetFileJumpContextRequest, GetFileRowsRequest, GetFileTreeRequest,
    },
    dto::{FileChildrenDto, FileJumpContextDto, FileRowsPageDto, FileTreeNodeDto, LocalDiskDto},
    CommandError,
};

use crate::state::AppState;

use super::support::{run_optional_read_case_command, run_read_case_command};

#[tauri::command]
pub async fn list_local_disks() -> Result<Vec<LocalDiskDto>, CommandError> {
    tauri::async_runtime::spawn_blocking(|| {
        app_services::datasource_service::list_local_disks()
            .map(|disks| {
                disks
                    .into_iter()
                    .map(|disk| LocalDiskDto {
                        disk_number: disk.disk_number,
                        path: disk.path.display().to_string(),
                        size: disk.size,
                    })
                    .collect()
            })
            .map_err(CommandError::from_typed_service_error)
    })
    .await
    .map_err(CommandError::from_join_error)?
}

/// Get children of a file tree node with explicit request.
#[tauri::command]
pub async fn get_file_children_request(
    state: State<'_, AppState>,
    mut request: GetFileChildrenRequest,
) -> Result<FileChildrenDto, CommandError> {
    request.validate().map_err(CommandError::invalid_input)?;
    let empty = FileChildrenDto {
        children: vec![],
        total_count: 0,
        offset: Some(request.offset),
        limit: Some(request.limit),
        truncated: Some(false),
    };

    run_optional_read_case_command(state.inner().clone(), empty, move |connection, active| {
        children(
            &EvidenceContext {
                connection,
                case_root: &active.case_root,
                case_id: &active.meta.id,
            },
            &request,
        )
        .map_err(CommandError::from_typed_service_error)
    })
    .await
}

/// Get the complete file tree for the current case with explicit visibility.
#[tauri::command]
pub async fn get_file_tree_request(
    state: State<'_, AppState>,
    request: GetFileTreeRequest,
) -> Result<Vec<FileTreeNodeDto>, CommandError> {
    run_optional_read_case_command(state.inner().clone(), vec![], move |connection, active| {
        tree(
            &EvidenceContext {
                connection,
                case_root: &active.case_root,
                case_id: &active.meta.id,
            },
            &request,
        )
        .map_err(CommandError::from_typed_service_error)
    })
    .await
}

/// Get file rows with explicit request parameters.
#[tauri::command]
pub async fn get_file_rows_request(
    state: State<'_, AppState>,
    mut request: GetFileRowsRequest,
) -> Result<FileRowsPageDto, CommandError> {
    request.validate().map_err(CommandError::invalid_input)?;
    let empty = FileRowsPageDto {
        rows: vec![],
        total_count: 0,
        offset: request.offset,
        limit: request.limit,
        truncated: false,
    };

    run_optional_read_case_command(state.inner().clone(), empty, move |connection, active| {
        rows(
            &EvidenceContext {
                connection,
                case_root: &active.case_root,
                case_id: &active.meta.id,
            },
            &request,
        )
        .map_err(CommandError::from_typed_service_error)
    })
    .await
}

/// Resolve a file jump target into directory context and row page offset.
#[tauri::command]
pub async fn get_file_jump_context(
    state: State<'_, AppState>,
    mut request: GetFileJumpContextRequest,
) -> Result<FileJumpContextDto, CommandError> {
    request.validate().map_err(CommandError::invalid_input)?;

    run_read_case_command(state.inner().clone(), move |connection, active| {
        jump(
            &EvidenceContext {
                connection,
                case_root: &active.case_root,
                case_id: &active.meta.id,
            },
            &request,
        )
        .map_err(|error| {
            if error.to_string().contains("not found") {
                CommandError::not_found("File")
            } else {
                CommandError::from_typed_service_error(error)
            }
        })
    })
    .await
}
