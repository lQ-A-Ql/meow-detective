use std::sync::Arc;

use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{
    analysis::requests, proto::meow::analysis::v1 as wire, structure_runs, CommandError,
};

use crate::commands::import::events::TauriImportEventSink;
use crate::commands::protobuf;
use crate::state::require_case;
use crate::state::ActiveCaseSnapshot;
use crate::state::AppState;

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
        let app = state
            .app_handle()
            .ok_or_else(|| CommandError::internal("Application handle is unavailable"))?;
        let events = Arc::new(TauriImportEventSink::new(&app, &expected.case_id));
        let capabilities = Arc::new(
            state
                .structure_run_capabilities()
                .with_import_events(events.clone())
                .with_processing_progress(events.clone())
                .with_case_projections(crate::case_projection_jobs::runtime(
                    state.task_manager(),
                    state.case_projection_requests(),
                    &app,
                ))
                .with_application_events(events),
        );
        state.with_active_case(&expected, |active| {
            app_services::analysis::AnalysisService::new()
                .start(active, request, state.task_manager(), capabilities)
                .map_err(CommandError::from_typed_service_error)
        })
    })
    .await
    .map_err(CommandError::from_join_error)?
}
