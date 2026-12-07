use super::super::command_support::ActiveCaseSnapshot;
use crate::{post_import_scheduler, state::AppState};
use domain::timeline::query::TimelineProjectionStatus;
use tauri::AppHandle;
use transport::CommandError;

pub(super) async fn run(
    state: AppState,
    active: ActiveCaseSnapshot,
    app: AppHandle,
    source: Option<String>,
) -> Result<TimelineProjectionStatus, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        app_services::post_import_service::rebuild_timeline(
            &post_import_scheduler::runtime(&state, Some(&app)),
            &active.meta.id,
            &active.case_root,
            source.as_deref(),
        )
        .map_err(CommandError::from_typed_service_error)
    })
    .await
    .map_err(CommandError::from_join_error)?
}
