use app_services::case_service;
use std::path::{Path, PathBuf};
use tauri::{AppHandle, State};
use transport::{commands::DeleteCaseRequest, CommandError};

use super::drain::ACTIVE_CASE_DRAIN_TIMEOUT;
use crate::{
    commands::case_commands::{
        close::drain_active_case_jobs,
        recent::{read_recent_cases, save_recent_cases},
        transition::{active_case_identity, clear_active_case_if_matches, ActiveCaseIdentity},
    },
    events::event_bridge,
    state::AppState,
};

fn same_path(left: &Path, right: &Path) -> bool {
    match (left.canonicalize(), right.canonicalize()) {
        (Ok(left), Ok(right)) => left == right,
        _ => left == right,
    }
}

#[tauri::command]
pub async fn delete_case(
    state: State<'_, AppState>,
    app: AppHandle,
    request: DeleteCaseRequest,
) -> Result<String, CommandError> {
    request.validate().map_err(CommandError::invalid_input)?;
    let app_state = state.inner().clone();
    let _lifecycle = app_state.case_transition().await?;
    let root = PathBuf::from(&request.case_root);
    let active_snapshot = active_case_identity(&app_state)?;
    let deleting_active_case = active_snapshot
        .as_ref()
        .map(|active| same_path(&active.case_root, &root))
        .unwrap_or(false);

    if deleting_active_case {
        let timeout = ACTIVE_CASE_DRAIN_TIMEOUT;
        let case_id = active_snapshot
            .as_ref()
            .map(|active| active.case_id.as_str())
            .unwrap_or("");
        drain_active_case_jobs(&app_state, case_id, timeout)?;
        let drained = app_state
            .retire_preview_case(case_id, timeout)
            .map_err(CommandError::from_service_error)?;
        if !drained {
            app_state.task_manager.reactivate_case(case_id);
            let _ = app_state.reactivate_preview_case(case_id);
            return Err(CommandError::timeout(
                "Timed out waiting for active preview reads to finish",
            ));
        }
        if let Err(error) = app_state.cleanup_mounts_for_case(case_id) {
            app_state.task_manager.reactivate_case(case_id);
            let _ = app_state.reactivate_preview_case(case_id);
            return Err(CommandError::from_service_error(error));
        }
    }

    if deleting_active_case {
        app_state.clear_case_read_pool()?;
    }
    let root_clone = root.clone();
    let worker_lifecycle = _lifecycle.clone();
    let delete_result = tauri::async_runtime::spawn_blocking(move || {
        let _lifecycle = worker_lifecycle;
        case_service::delete_case_in(&root_clone).map_err(CommandError::from_typed_service_error)
    })
    .await
    .map_err(CommandError::from_join_error)?;
    if let Err(error) = delete_result {
        if deleting_active_case {
            if let Some(active) = &active_snapshot {
                app_state.task_manager.reactivate_case(&active.case_id);
                let _ = app_state.reactivate_preview_case(&active.case_id);
            }
        }
        return Err(error);
    }

    if deleting_active_case {
        if let Some(active) = active_snapshot.as_ref() {
            clear_deleted_active_case(&app_state, &app, active)?;
        }
    }

    let mut recent = read_recent_cases().unwrap_or_else(|error| {
        tracing::warn!("Failed to read recent cases, starting fresh: {}", error);
        Vec::new()
    });
    recent.retain(|item| {
        item.case_root != request.case_root && !same_path(Path::new(&item.case_root), &root)
    });
    save_recent_cases(&recent)?;

    Ok("Case deleted".to_string())
}

fn clear_deleted_active_case(
    state: &AppState,
    app: &AppHandle,
    active: &ActiveCaseIdentity,
) -> Result<(), CommandError> {
    if !clear_active_case_if_matches(state, active)? {
        return Err(CommandError::conflict(
            "Active case changed while it was being deleted",
        ));
    }
    let _ = state.clear_runtime_cache_for_case(&active.case_id);
    app_services::file_service::clear_e01_reader_cache_for_case(&active.case_id);
    event_bridge::emit_case_closed(app, &active.case_id);
    Ok(())
}
