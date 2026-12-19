use super::super::support::{evtx_request, page_request, run_bound_read, source_request};
use crate::state::AppState;
use app_services::analysis as analysis_service;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::CommandError;

macro_rules! paged_summary {
    ($command:ident, $service:ident, $response:ident) => {
        #[tauri::command(async)]
        pub fn $command(
            state: State<'_, AppState>,
            request: Request<'_>,
        ) -> impl std::future::Future<Output = Response> + Send + 'static {
            let request = page_request(state.inner(), &request);
            let state = state.inner().clone();
            async move {
                let result = match request {
                    Ok((active, request)) => {
                        run_bound_read(state, active, move |connection, active| {
                            analysis_service::$service(
                                connection,
                                &active.case_root,
                                &active.meta.id,
                                &request.source.data_source_id,
                                &request.source.result,
                                request.offset,
                                request.limit,
                            )
                            .map_err(CommandError::from_typed_service_error)
                        })
                        .await
                    }
                    Err(error) => Err(error),
                };
                Response::new(transport::analysis::$response(result))
            }
        }
    };
}

paged_summary!(
    get_registry_extraction_summary,
    get_source_registry_summary,
    registry_summary
);
paged_summary!(
    get_browser_history_summary,
    get_source_browser_summary,
    browser_summary
);
paged_summary!(
    get_email_extraction_summary,
    get_source_email_summary,
    email_summary
);
paged_summary!(
    get_linux_artifact_summary,
    get_source_linux_summary,
    linux_summary
);

#[tauri::command(async)]
pub fn get_registry_structured_summary(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = source_request(state.inner(), &request);
    let state = state.inner().clone();
    async move {
        let result = match request {
            Ok((active, request)) => {
                run_bound_read(state, active, move |connection, active| {
                    analysis_service::get_source_registry_structured_summary(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &request.data_source_id,
                        &request.result,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::analysis::registry_structured(result))
    }
}

#[tauri::command(async)]
pub fn get_evtx_event_summary(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = evtx_request(state.inner(), &request);
    let state = state.inner().clone();
    async move {
        let result = match request {
            Ok((active, request)) => {
                run_bound_read(state, active, move |connection, active| {
                    analysis_service::get_source_evtx_summary(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                        &request.page.source.data_source_id,
                        &request.page.source.result,
                        request.view,
                        request.page.offset,
                        request.page.limit,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::analysis::evtx_summary(result))
    }
}
