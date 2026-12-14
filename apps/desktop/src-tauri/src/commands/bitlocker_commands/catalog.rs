use crate::commands::command_support::run_active_case_command;
use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::CommandError;

#[tauri::command(async)]
pub fn import_unlocked_bitlocker_catalog(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = super::support::volume_request(&request);
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(input) => import(state, input).await,
            Err(error) => Err(error),
        };
        Response::new(transport::bitlocker::catalog_response(result))
    }
}

async fn import(
    state: AppState,
    input: domain::bitlocker::BitLockerVolumeTarget,
) -> Result<domain::bitlocker::BitLockerCatalogImport, CommandError> {
    let preview = state.preview_runtime().clone();
    let runtime = state.bitlocker_runtime().clone();
    let keys = state.bitlocker_key_store().clone();
    let capabilities = state.structure_run_capabilities().clone();
    let tasks = state.task_manager().clone();
    let scheduling_tasks = tasks.clone();
    let scheduled = run_active_case_command(state, move |connection, active| {
        if input.source_revision.case_id != active.case_id {
            return Err(CommandError::invalid_input(
                "sourceRevision belongs to a different case",
            ));
        }
        let runtimes = app_services::bitlocker_service::BitLockerRuntimeContext::new(
            &preview,
            &runtime,
            keys.as_ref(),
        );
        app_services::structure_unlocked_import_service::schedule_unlocked_catalog(
            app_services::structure_unlocked_import_service::UnlockedCatalogImport {
                connection,
                root: &active.case_root,
                source_revision: &input.source_revision,
                partition_index: input.partition_index,
                readers: runtimes,
                capabilities,
                tasks: &scheduling_tasks,
            },
        )
        .map_err(CommandError::from_typed_service_error)
    })
    .await?;
    tauri::async_runtime::spawn_blocking(move || {
        app_services::structure_unlocked_import_service::finish_unlocked_catalog(scheduled, &tasks)
            .map_err(CommandError::from_typed_service_error)
    })
    .await
    .map_err(CommandError::from_join_error)?
}
