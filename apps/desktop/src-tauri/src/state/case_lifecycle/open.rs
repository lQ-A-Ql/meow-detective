use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use app_services::cases as case_service;
use tauri::AppHandle;
use transport::CommandError;

use super::{
    lifecycle_support::initialize_and_remember,
    open_restore::restore_enabled_bitlocker_volumes,
    recovery::recover_interrupted_jobs,
    transition::{begin_active_case_transition, same_path, ActiveCaseIdentity},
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
    let worker = app_state.clone();
    let access = _lifecycle.clone();
    let (meta, transition) = tauri::async_runtime::spawn_blocking(move || {
        let _access = access;
        let active =
            case_service::open_case(&open_root).map_err(CommandError::from_typed_service_error)?;
        let meta = active.meta.clone();
        let transition = begin_active_case_transition(&worker, active, Duration::from_secs(5))?;
        if let Err(error) = initialize_and_remember(&worker, &open_root, &meta) {
            transition.rollback(&worker, Duration::from_secs(5));
            return Err(error);
        }
        Ok((meta, transition))
    })
    .await
    .map_err(CommandError::from_join_error)??;
    restore_enabled_bitlocker_volumes(&app_state, &root, &meta, _lifecycle.clone()).await;
    let worker = app_state.clone();
    let access = _lifecycle.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _access = access;
        transition.commit();
        recover_interrupted_jobs(&worker);
    })
    .await
    .map_err(CommandError::from_join_error)?;
    let identity = super::transition::require_case_identity(&app_state, &meta.id.0)?;
    event_bridge::emit_case_opened(&app, &meta.id.0, &meta.name);
    drop(_lifecycle);
    schedule_open_recovery(app_state, app, identity, meta.clone());
    Ok(meta)
}

#[derive(Debug)]
enum OpenRecovery {
    Projection,
    PostImport,
    Search,
    #[cfg(feature = "mcp")]
    Mcp(crate::mcp_host::recovery::PendingDispatches),
}

impl OpenRecovery {
    fn run(
        &mut self,
        state: &AppState,
        app: &AppHandle,
        case: &crate::state::ActiveCaseSnapshot,
    ) -> Result<(), CommandError> {
        match self {
            Self::Projection => state.with_case_write_session(case, |connection| {
                crate::case_projection_jobs::recover_pending(
                    &state.task_manager,
                    &state.case_projection_requests,
                    app,
                    connection,
                    &case.case_id,
                    &case.case_root,
                )
                .map(|_| ())
            }),
            Self::PostImport => state.with_case_write_session(case, |connection| {
                crate::post_import_scheduler::enqueue_case_pending(
                    state,
                    Some(app),
                    connection,
                    &case.case_id,
                    &case.case_root,
                )
                .map(|_| ())
            }),
            Self::Search => app_services::import::rebuild_invalid_search_indexes(
                &crate::post_import_scheduler::runtime(state, Some(app)),
                &case.case_root,
                &case.meta.id,
            )
            .map(|_| ())
            .map_err(CommandError::from_typed_service_error),
            #[cfg(feature = "mcp")]
            Self::Mcp(dispatches) => dispatches.recover(state, case),
        }
    }
}

/// Retire pending work when the original case session no longer owns it.
fn retain_pending_recovery(
    pending: &mut Vec<OpenRecovery>,
    expected: &ActiveCaseIdentity,
    active: Option<&ActiveCaseIdentity>,
    mut run: impl FnMut(&mut OpenRecovery) -> bool,
) {
    if active != Some(expected) {
        pending.clear();
        return;
    }
    pending.retain_mut(|step| !run(step));
}

fn schedule_open_recovery(
    state: AppState,
    app: AppHandle,
    case: ActiveCaseIdentity,
    meta: domain::CaseMeta,
) {
    tauri::async_runtime::spawn(async move {
        let mut pending = vec![
            OpenRecovery::Projection,
            OpenRecovery::PostImport,
            OpenRecovery::Search,
            #[cfg(feature = "mcp")]
            OpenRecovery::Mcp(Default::default()),
        ];
        let delays = [0, 250, 1000, 3000];
        for (index, delay) in delays.into_iter().enumerate() {
            tokio::time::sleep(Duration::from_millis(delay)).await;
            let Ok(access) =
                tokio::time::timeout(Duration::from_secs(5), state.wait_case_access()).await
            else {
                continue;
            };
            let worker = state.clone();
            let app = app.clone();
            let identity = case.clone();
            let meta = meta.clone();
            match tauri::async_runtime::spawn_blocking(move || -> Result<_, CommandError> {
                let current = super::transition::active_case_identity(&worker)?;
                let snapshot = crate::state::ActiveCaseSnapshot {
                    case_id: identity.case_id.clone(),
                    session_id: identity.session_id.clone(),
                    case_root: identity.case_root.clone(),
                    meta,
                    _access: access,
                };
                retain_pending_recovery(&mut pending, &identity, current.as_ref(), |step| {
                    match step.run(&worker, &app, &snapshot) {
                        Ok(()) => true,
                        Err(error) => {
                            tracing::warn!(?step, attempt = index + 1, %error, "Case-open recovery step failed");
                            false
                        }
                    }
                });
                Ok(pending)
            }).await {
                Ok(Ok(remaining)) => pending = remaining,
                Ok(Err(error)) => {
                    tracing::error!(%error, "Could not validate case-open recovery session");
                    return;
                }
                Err(error) => {
                    tracing::error!(%error, "Case-open recovery worker failed");
                    return;
                }
            }
            if pending.is_empty() {
                return;
            }
        }
        tracing::error!(case_id = %case.case_id, ?pending, "Case-open recovery exhausted retries; reopen the case to retry");
    });
}

pub(crate) fn current_case_summary(
    state: &AppState,
    root: &Path,
) -> Result<Option<domain::CaseMeta>, CommandError> {
    let active = state
        .active_case
        .lock()
        .map_err(|error| CommandError::from_lock_error("Case", error))?
        .clone();
    Ok(active
        .as_ref()
        .filter(|active| same_path(&active.case_root, root))
        .map(|active| active.meta.clone()))
}

#[cfg(test)]
#[path = "../../../tests/unit/state/case_open_recovery.rs"]
mod tests;
