use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use app_services::case_service;
use tauri::{AppHandle, State};
use transport::{commands::OpenCaseRequest, dto::CaseSummaryDto, CommandError};

use super::{
    lifecycle_support::{initialize_and_remember, meta_to_dto},
    open_restore::restore_enabled_bitlocker_volumes,
    recovery::recover_interrupted_jobs,
    transition::{begin_active_case_transition, same_path},
};
use crate::{events::event_bridge, state::AppState};

#[tauri::command]
pub async fn open_case(
    state: State<'_, AppState>,
    app: AppHandle,
    request: OpenCaseRequest,
) -> Result<CaseSummaryDto, CommandError> {
    request.validate().map_err(CommandError::invalid_input)?;
    let app_state = state.inner().clone();
    let _lifecycle = app_state.case_transition().await?;
    let root = PathBuf::from(&request.case_root);
    if let Some(current) = current_case_summary(&app_state, &root)? {
        return Ok(current);
    }
    let open_root = root.clone();
    let active = tauri::async_runtime::spawn_blocking(move || {
        case_service::open_case(&open_root).map_err(CommandError::from_typed_service_error)
    })
    .await
    .map_err(CommandError::from_join_error)??;
    let dto = meta_to_dto(&active.meta);
    let transition = begin_active_case_transition(&app_state, active, Duration::from_secs(5))?;
    if let Err(error) = initialize_and_remember(&app_state, &root, &dto) {
        transition.rollback(&app_state, Duration::from_secs(5));
        return Err(error);
    }
    restore_enabled_bitlocker_volumes(&app_state, &root, &dto, _lifecycle.clone()).await;
    transition.commit(&app_state);
    recover_interrupted_jobs(&app_state);
    let mut pending_projection = false;
    if let Ok(conn) = app_state.get_transition_connection() {
        match persistence_sqlite::repositories::structure_lifecycle_repo::StructureLifecycleRepo::new(
            &conn,
        )
        .list_pending_followups(&dto.id, 1)
        {
            Ok(pending) => pending_projection = !pending.is_empty(),
            Err(error) => {
                tracing::warn!(%error, case_id = %dto.id, "Pending projection lookup failed");
            }
        }
    }
    if pending_projection {
        if let Err(error) =
            crate::case_projection_jobs::schedule(&app_state.task_manager, &app, &dto.id, &root)
        {
            tracing::warn!(%error, case_id = %dto.id, "Pending projection could not be scheduled");
        }
    }
    crate::post_import_scheduler::enqueue_case_pending(&app_state, Some(&app), &dto.id, &root)?;
    event_bridge::emit_case_opened(&app, &dto.id, &dto.name);
    Ok(dto)
}

pub(super) fn current_case_summary(
    state: &AppState,
    root: &Path,
) -> Result<Option<CaseSummaryDto>, CommandError> {
    let active = state
        .active_case
        .lock()
        .map_err(|error| CommandError::from_lock_error("Case", error))?;
    Ok(active
        .as_ref()
        .filter(|active| same_path(&active.case_root, root))
        .map(|active| meta_to_dto(&active.meta)))
}
