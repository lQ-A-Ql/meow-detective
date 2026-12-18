use app_services::analysis as analysis_service;
use domain::DataSourceId;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::analysis::classification::v1 as wire, CommandError};

use crate::commands::command_support::run_bound_case_read_command;
use crate::state::require_case;
use crate::state::AppState;

#[tauri::command(async)]
pub fn get_file_classification_board(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request =
        crate::commands::protobuf::decode::<wire::GetFileClassificationBoardRequest>(&request)
            .and_then(|request| {
                if request.data_source_id.is_empty()
                    || request
                        .sample_size
                        .is_some_and(|value| !(1..=5000).contains(&value))
                {
                    return Err(CommandError::invalid_input(
                        "classification request is invalid",
                    ));
                }
                Ok((require_case(state.inner(), &request.case_id)?, request))
            });
    let app_state = state.inner().clone();
    let source_runtime = analysis_service::AnalysisSourceReadRuntime::with_bitlocker_runtime(
        app_state.bitlocker_runtime().clone(),
    );
    async move {
        let result = match request {
            Ok((active, request)) => {
                let data_source_id = DataSourceId(request.data_source_id);
                let magic_read_limit = request.sample_size.unwrap_or(300);
                run_bound_case_read_command(app_state, active, move |case_conn, active| {
                    analysis_service::get_file_classification_board(
                        case_conn,
                        &active.case_root,
                        &active.meta.id,
                        &data_source_id,
                        magic_read_limit,
                        &source_runtime,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::classification::response(result))
    }
}
