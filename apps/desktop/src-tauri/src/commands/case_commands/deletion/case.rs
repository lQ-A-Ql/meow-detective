use app_services::case_service;
use std::path::{Path, PathBuf};
use tauri::{
    ipc::{Request, Response},
    AppHandle, State,
};
use transport::{proto::meow::cases::v1 as wire, CommandError};

use super::drain::ACTIVE_CASE_DRAIN_TIMEOUT;
use crate::{
    commands::case_commands::{
        close::drain_active_case_jobs,
        recent_store::{read_recent_cases, save_recent_cases},
        transition::{
            active_case_identity, clear_active_case_if_matches, same_path, ActiveCaseIdentity,
        },
    },
    events::event_bridge,
    state::AppState,
};

#[tauri::command(async)]
pub fn delete_case(
    state: State<'_, AppState>,
    app: AppHandle,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = super::super::super::protobuf::decode::<wire::DeleteCaseRequest>(&request)
        .and_then(|input| transport::cases::case_root(input.case_root));
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok(root) => execute(state, app, root).await,
            Err(error) => Err(error),
        };
        Response::new(transport::cases::delete_response(result))
    }
}

async fn execute(app_state: AppState, app: AppHandle, root: PathBuf) -> Result<(), CommandError> {
    let _lifecycle = app_state.case_transition().await?;
    let mut recent = read_recent_cases()?;
    let active =
        active_case_identity(&app_state)?.filter(|active| same_path(&active.case_root, &root));
    if let Some(active) = &active {
        let timeout = ACTIVE_CASE_DRAIN_TIMEOUT;
        let case_id = &active.case_id;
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

    if let Some(active) = &active {
        release_active_case_for_deletion(&app_state, active)?;
        event_bridge::emit_case_closed(&app, &active.case_id);
    }
    let root_clone = root.clone();
    let worker_lifecycle = _lifecycle.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _lifecycle = worker_lifecycle;
        case_service::delete_case_in(&root_clone).map_err(CommandError::from_typed_service_error)
    })
    .await
    .map_err(CommandError::from_join_error)??;

    recent.retain(|item| !same_path(Path::new(&item.case_root), &root));
    save_recent_cases(&recent)?;

    Ok(())
}

fn release_active_case_for_deletion(
    state: &AppState,
    active: &ActiveCaseIdentity,
) -> Result<(), CommandError> {
    if !clear_active_case_if_matches(state, active)? {
        return Err(CommandError::conflict(
            "Active case changed while it was being deleted",
        ));
    }
    app_services::evidence::clear_e01_reader_cache_for_case(&active.case_id);
    Ok(())
}

#[cfg(test)]
#[path = "../../../../tests/unit/commands/case_commands/deletion.rs"]
mod tests;
