use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use app_services::case_service;
use tauri::AppHandle;
use transport::CommandError;

use super::{
    lifecycle_support::initialize_and_remember,
    open_restore::restore_enabled_bitlocker_volumes,
    recovery::recover_interrupted_jobs,
    transition::{begin_active_case_transition, same_path},
};
use crate::{events::event_bridge, state::AppState};

pub(crate) async fn execute(
    app_state: AppState,
    app: AppHandle,
    root: PathBuf,
) -> Result<domain::CaseMeta, CommandError> {
    let _lifecycle = match super::admission::open(&app_state, &root).await? {
        super::admission::OpenAdmission::Current(current) => return Ok(current),
        super::admission::OpenAdmission::Transition(access) => access,
    };
    let open_root = root.clone();
    let active = tauri::async_runtime::spawn_blocking(move || {
        case_service::open_case(&open_root).map_err(CommandError::from_typed_service_error)
    })
    .await
    .map_err(CommandError::from_join_error)??;
    let meta = active.meta.clone();
    let transition = begin_active_case_transition(&app_state, active, Duration::from_secs(5))?;
    if let Err(error) = initialize_and_remember(&app_state, &root, &meta) {
        transition.rollback(&app_state, Duration::from_secs(5));
        return Err(error);
    }
    restore_enabled_bitlocker_volumes(&app_state, &root, &meta, _lifecycle.clone()).await;
    transition.commit();
    recover_interrupted_jobs(&app_state);
    crate::case_projection_jobs::recover_pending(&app_state.task_manager, &app, &meta.id.0, &root)?;
    crate::post_import_scheduler::enqueue_case_pending(&app_state, Some(&app), &meta.id.0, &root)?;
    app_services::post_import_service::rebuild_invalid_search_indexes(
        &crate::post_import_scheduler::runtime(&app_state, Some(&app)),
        &root,
        &meta.id,
    )
    .map_err(CommandError::from_typed_service_error)?;
    drop(_lifecycle);
    let snapshot = crate::state::case_access::require_active_case(&app_state)?;
    if snapshot.case_id != meta.id.0 {
        return Err(CommandError::conflict("案件已经切换"));
    }
    crate::mcp_host::recovery::recover_pending(&app_state, &snapshot)?;
    event_bridge::emit_case_opened(&app, &meta.id.0, &meta.name);
    Ok(meta)
}

pub(crate) fn current_case_summary(
    state: &AppState,
    root: &Path,
) -> Result<Option<domain::CaseMeta>, CommandError> {
    let active = state
        .active_case
        .lock()
        .map_err(|error| CommandError::from_lock_error("Case", error))?;
    Ok(active
        .as_ref()
        .filter(|active| same_path(&active.case_root, root))
        .map(|active| active.meta.clone()))
}
