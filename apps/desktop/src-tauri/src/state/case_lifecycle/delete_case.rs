use app_services::cases as case_service;
use std::path::{Path, PathBuf};
use tauri::AppHandle;
use transport::CommandError;

use super::drain::ACTIVE_CASE_DRAIN_TIMEOUT;
use super::{
    close::drain_active_case_jobs,
    recent_store::{read_recent_cases, save_recent_cases},
    transition::{
        active_case_identity, clear_active_case_if_matches, same_path, ActiveCaseIdentity,
    },
};
use crate::{events::event_bridge, state::AppState};

pub(crate) async fn execute(
    app_state: AppState,
    app: AppHandle,
    root: PathBuf,
) -> Result<(), CommandError> {
    let lifecycle =
        super::admission::begin(&app_state, super::admission::Retirement::Path(&root)).await?;
    tauri::async_runtime::spawn_blocking(move || {
        let _lifecycle = lifecycle;
        delete_owned(app_state, app, root)
    })
    .await
    .map_err(CommandError::from_join_error)?
}

fn delete_owned(app_state: AppState, app: AppHandle, root: PathBuf) -> Result<(), CommandError> {
    let mut recent = read_recent_cases()?;
    let active =
        active_case_identity(&app_state)?.filter(|active| same_path(&active.case_root, &root));
    if let Some(active) = &active {
        let timeout = ACTIVE_CASE_DRAIN_TIMEOUT;
        let case_id = &active.case_id;
        drain_active_case_jobs(&app_state, case_id, timeout)?;
        let drained = app_state.retire_preview_case(case_id, timeout)?;
        if !drained {
            app_state.task_manager.reactivate_case(case_id);
            let _ = app_state.reactivate_preview_case(case_id);
            return Err(CommandError::timeout(
                "Timed out waiting for active preview reads to finish",
            ));
        }
        #[cfg(any(feature = "mount", feature = "emulation"))]
        if let Err(error) = app_state.cleanup_mounts_for_case(case_id) {
            app_state.task_manager.reactivate_case(case_id);
            let _ = app_state.reactivate_preview_case(case_id);
            return Err(error);
        }
    }

    if let Some(active) = &active {
        release_active_case_for_deletion(&app_state, active)?;
    }
    case_service::delete_case_in(&root).map_err(CommandError::from_typed_service_error)?;

    recent.retain(|item| !same_path(Path::new(&item.case_root), &root));
    save_recent_cases(&recent)?;
    if let Some(active) = &active {
        event_bridge::emit_case_closed(&app, &active.case_id);
    }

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
#[path = "../../../tests/unit/commands/case_commands/deletion.rs"]
mod tests;
