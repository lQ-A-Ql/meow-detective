use std::sync::Arc;

use app_services::import::{ImportService, ImportSettings};
use tauri::{AppHandle, State};
use transport::{
    commands::ImportDataSourceRequest, dto::StructureRunSubmissionResultDto, CommandError,
};

use super::structure_queue::{schedule, StructureImportSchedule};
use crate::state::AppState;

pub async fn import_data_source(
    state: State<'_, AppState>,
    app: AppHandle,
    request: ImportDataSourceRequest,
) -> Result<StructureRunSubmissionResultDto, CommandError> {
    let app_state = state.inner().clone();
    let app_clone = app.clone();

    tauri::async_runtime::spawn_blocking(move || {
        let _access = app_state.case_access()?;
        let settings = super::preparation::load_import_settings(&app_state.app_settings_path);
        let guard = app_state
            .active_case
            .lock()
            .map_err(|error| CommandError::from_lock_error("Case", error))?;
        let active = guard.as_ref().ok_or_else(CommandError::no_active_case)?;
        let task = ImportService::new().submit(
            active,
            super::preparation::import_request(
                request,
                ImportSettings {
                    analysis_mode: super::preparation::import_analysis_mode_from_settings(
                        &settings.import_analysis_mode,
                    ),
                    max_import_workers: settings.max_import_workers,
                    max_analysis_workers: settings.max_analysis_workers,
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
