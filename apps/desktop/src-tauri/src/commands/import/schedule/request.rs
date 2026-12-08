use std::sync::Arc;

use app_services::import::{ImportService, ImportSettings};
use structure_runtime::structure_runtime::RuntimeCapabilityPort;
use tauri::AppHandle;
use transport::{proto::meow::imports::v1 as wire, CommandError};

use super::super::events::TauriImportEventSink;
use crate::state::AppState;

pub async fn import_data_source(
    app_state: AppState,
    app: AppHandle,
    request: wire::ImportDataSourceRequest,
    expected: crate::commands::command_support::ActiveCaseSnapshot,
) -> Result<domain::structure::RunReference, CommandError> {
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
        let events = Arc::new(TauriImportEventSink::new(&app, &active.meta.id.0));
        let capabilities: Arc<dyn RuntimeCapabilityPort> = Arc::new(
            app_state
                .structure_run_capabilities
                .with_import_events(events.clone())
                .with_processing_progress(events.clone())
                .with_application_events(events),
        );
        ImportService::new()
            .start(
                active,
                super::preparation::import_request(
                    request,
                    ImportSettings {
                        analysis_mode: settings.import_analysis_mode,
                        max_import_workers: settings
                            .max_import_workers
                            .map(|workers| workers as usize),
                        max_analysis_workers: settings
                            .max_analysis_workers
                            .map(|workers| workers as usize),
                    },
                )?,
                &app_state.task_manager,
                capabilities,
            )
            .map_err(CommandError::from_typed_service_error)
    })
    .await
    .map_err(CommandError::from_join_error)?
}
