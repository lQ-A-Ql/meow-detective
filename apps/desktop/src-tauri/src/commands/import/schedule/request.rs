use std::sync::Arc;

use app_services::import::{ImportService, ImportSettings};
use tauri::AppHandle;
use transport::{proto::meow::imports::v1 as wire, CommandError};

use super::structure_queue::{schedule, StructureImportSchedule};
use crate::state::AppState;

pub async fn import_data_source(
    app_state: AppState,
    app: AppHandle,
    request: wire::ImportDataSourceRequest,
    expected: crate::commands::command_support::ActiveCaseSnapshot,
) -> Result<domain::source_query::RunReference, CommandError> {
    let app_clone = app.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let _case_access = expected._access;
        let settings = app_services::settings_service::load(&app_state.app_settings_path)
            .map_err(CommandError::from_typed_service_error)?;
        let guard = app_state
            .active_case
            .lock()
            .map_err(|error| CommandError::from_lock_error("Case", error))?;
        let active = guard.as_ref().ok_or_else(CommandError::no_active_case)?;
        if active.session_id != expected.session_id || active.meta.id.0 != expected.case_id {
            return Err(CommandError::conflict("Case context changed"));
        }
        let task = ImportService::new().submit(
            active,
            super::preparation::import_request(
                request,
                ImportSettings {
                    analysis_mode: settings.import_analysis_mode,
                    max_import_workers: settings.max_import_workers.map(|workers| workers as usize),
                    max_analysis_workers: settings
                        .max_analysis_workers
                        .map(|workers| workers as usize),
                },
            )?,
        )?;
        schedule(StructureImportSchedule {
            task,
            active,
            app: Some(app_clone),
            tasks: app_state.task_manager.clone(),
            capabilities: Arc::clone(&app_state.structure_run_capabilities),
        })
    })
    .await
    .map_err(CommandError::from_join_error)?
}
