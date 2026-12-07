use std::sync::Arc;

use structure_runtime::structure_runtime::RuntimeCapabilityPort;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::structure::v1 as wire, structure_runs as codec, CommandError};

use crate::state::AppState;

#[tauri::command(async)]
pub fn retry_structure_run(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = crate::commands::protobuf::decode::<wire::RetryRunRequest>(&request)
        .and_then(codec::retry_request)
        .and_then(|input| {
            let expected = crate::commands::command_support::require_case(&state, &input.case_id)?;
            let app = state
                .inner()
                .app_handle()
                .ok_or_else(|| CommandError::internal("Application handle is unavailable"))?;
            Ok((input, expected, app))
        });
    let base_capabilities = Arc::clone(&state.structure_run_capabilities);
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((input, expected, app)) => {
                super::support::execute(state, expected, move |service, active| {
                    let events =
                        Arc::new(crate::commands::import::events::TauriImportEventSink::new(
                            &app,
                            &active.meta.id.0,
                        ));
                    let capabilities: Arc<dyn RuntimeCapabilityPort> = Arc::new(
                        base_capabilities
                            .with_import_events(events.clone())
                            .with_processing_progress(events),
                    );
                    service
                        .retry_with_capabilities(active, &input, capabilities)
                        .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(codec::reference_response(result))
    }
}
