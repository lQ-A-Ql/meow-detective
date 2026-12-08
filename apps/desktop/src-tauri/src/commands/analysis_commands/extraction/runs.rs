use std::sync::Arc;

use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{
    analysis::requests, proto::meow::analysis::v1 as wire, structure_runs, CommandError,
};

use crate::{
    commands::{
        command_support::{require_case, ActiveCaseSnapshot},
        import::events::TauriImportEventSink,
        protobuf,
    },
    state::AppState,
};

#[tauri::command(async)]
pub fn run_plugin_extraction(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = protobuf::decode::<wire::PluginRunRequest>(&request)
        .and_then(requests::plugin_run)
        .and_then(|request| {
            let active = require_case(&state, &request.capture.source.case_id)?;
            Ok((active, request))
        });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((active, request)) => run(state, active, request).await,
            Err(error) => Err(error),
        };
        Response::new(structure_runs::reference_response(result))
    }
}

async fn run(
    state: AppState,
    expected: ActiveCaseSnapshot,
    request: domain::analysis_query::requests::PluginRunRequest,
) -> Result<domain::structure::RunReference, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        let _access = expected._access;
        let guard = state
            .active_case
            .lock()
            .map_err(|error| CommandError::from_lock_error("Case", error))?;
        let active = guard.as_ref().ok_or_else(CommandError::no_active_case)?;
        if active.meta.id.0 != expected.case_id || active.session_id != expected.session_id {
            return Err(CommandError::conflict("Case context changed"));
        }
        let app = state
            .app_handle()
            .ok_or_else(|| CommandError::internal("Application handle is unavailable"))?;
        let events = Arc::new(TauriImportEventSink::new(&app, &active.meta.id.0));
        let capabilities = Arc::new(
            state
                .structure_run_capabilities
                .with_import_events(events.clone())
                .with_processing_progress(events.clone())
                .with_application_events(events),
        );
        app_services::analysis::AnalysisService::new()
            .start(active, request, &state.task_manager, capabilities)
            .map_err(CommandError::from_typed_service_error)
    })
    .await
    .map_err(CommandError::from_join_error)?
}
