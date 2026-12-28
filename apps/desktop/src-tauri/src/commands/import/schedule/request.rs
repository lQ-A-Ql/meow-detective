use std::sync::Arc;

use app_services::import::RuntimeCapabilityPort;
use app_services::import::{ImportService, ImportSettings};
use tauri::AppHandle;
use transport::{proto::meow::imports::v1 as wire, CommandError};

use super::super::events::TauriImportEventSink;
use crate::state::AppState;

pub async fn import_data_source(
    app_state: AppState,
    app: AppHandle,
    request: wire::ImportDataSourceRequest,
    expected: crate::state::ActiveCaseSnapshot,
) -> Result<domain::import::ImportAcceptance, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let settings = app_services::load_app_settings(app_state.app_settings_path())
            .map_err(CommandError::from_typed_service_error)?;
        let events = Arc::new(TauriImportEventSink::new(&app, &expected.case_id));
        let capabilities: Arc<dyn RuntimeCapabilityPort> = Arc::new(
            app_state
                .structure_run_capabilities()
                .with_import_events(events.clone())
                .with_processing_progress(events.clone())
                .with_case_projections(crate::case_projection_jobs::runtime(
                    app_state.task_manager(),
                    app_state.case_projection_requests(),
                    &app,
                ))
                .with_application_events(events),
        );
        app_state.with_case_write_session(&expected, |connection| {
            ImportService::new()
                .start(
                    connection,
                    &expected.meta.id,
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
                    app_state.task_manager(),
                    capabilities,
                )
                .map_err(CommandError::from_typed_service_error)
        })
    })
    .await
    .map_err(CommandError::from_join_error)?
}
