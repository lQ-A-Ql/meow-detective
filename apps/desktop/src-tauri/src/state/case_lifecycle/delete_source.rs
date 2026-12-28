use app_services::cases as case_service;
use std::time::Instant;
use transport::proto::meow::cases::v1::DataSourceDeleted;
use transport::CommandError;

use super::drain::{drain_source_tasks, preview_drain_timeout, ACTIVE_CASE_DRAIN_TIMEOUT};
use crate::state::AppState;

pub(crate) async fn execute(
    app_state: AppState,
    app: tauri::AppHandle,
    data_source_id: String,
    expected: super::transition::ActiveCaseIdentity,
) -> Result<DataSourceDeleted, CommandError> {
    let _lifecycle = super::admission::begin(
        &app_state,
        super::admission::Retirement::Source(&expected, &data_source_id),
    )
    .await?;
    if super::transition::active_case_identity(&app_state)?.as_ref() != Some(&expected) {
        return Err(CommandError::conflict("Case context changed"));
    }
    let worker_state = app_state.clone();
    let worker_lifecycle = _lifecycle.clone();
    tauri::async_runtime::spawn_blocking(move || {
        let _lifecycle = worker_lifecycle;
        let (db_path, case_root, case_id) = {
            let guard = worker_state
                .active_case
                .lock()
                .map_err(|e| CommandError::from_lock_error("Case", e))?;
            let active = guard.as_ref().ok_or_else(CommandError::no_active_case)?;
            (
                active.db_path(),
                active.case_root.clone(),
                active.meta.id.clone(),
            )
        };
        let timeout = ACTIVE_CASE_DRAIN_TIMEOUT;
        let drain_started = Instant::now();
        drain_source_tasks(&worker_state, &case_id.0, &data_source_id, timeout)?;
        let mut conn = app_services::cases::open_existing_case_db(&db_path)
            .map_err(CommandError::from_typed_service_error)?;
        app_services::import::cancel_source_runs(
            &mut conn,
            &case_root,
            &case_id.0,
            &data_source_id,
        )
        .map_err(CommandError::from_typed_service_error)?;
        let deletion = (|| {
            if !worker_state.retire_preview_source(
                &case_id.0,
                &data_source_id,
                timeout.saturating_sub(drain_started.elapsed()),
            )? {
                return Err(preview_drain_timeout(
                    &case_id.0,
                    &data_source_id,
                    timeout,
                    drain_started.elapsed(),
                ));
            }
            #[cfg(any(feature = "mount", feature = "emulation"))]
            worker_state.cleanup_mounts_for_source(&case_id.0, &data_source_id)?;
            app_services::evidence::clear_e01_reader_cache_for_case(&case_id.0);
            let cleanup_pending =
                match case_service::delete_data_source_in(&mut conn, &case_root, &data_source_id) {
                    Ok(()) => false,
                    Err(
                        error @ case_service::CaseServiceError::DataSourceDeleteCleanupPending {
                            ..
                        },
                    ) => {
                        tracing::warn!(%error, "Data source deleted; storage cleanup pending");
                        true
                    }
                    Err(error) => return Err(CommandError::from_typed_service_error(error)),
                };
            _lifecycle.mark_source_deleted();
            if let Err(error) = crate::case_projection_jobs::recover_pending(
                worker_state.task_manager(),
                worker_state.case_projection_requests(),
                &app,
                &conn,
                &case_id.0,
                &case_root,
            ) {
                tracing::warn!(%error, "Could not schedule case projection after deleting source");
            }
            Ok(DataSourceDeleted { cleanup_pending })
        })();
        if deletion.is_err() {
            let _ = worker_state.reactivate_preview_source(&case_id.0, &data_source_id);
        }
        deletion
    })
    .await
    .map_err(CommandError::from_join_error)?
}
