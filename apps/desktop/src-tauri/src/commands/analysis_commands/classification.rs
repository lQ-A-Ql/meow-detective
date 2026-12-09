use analysis_core::analysis_service;
use domain::DataSourceId;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::analysis::classification::v1 as wire, CommandError};

use super::support::run_read_case_command;
use crate::state::AppState;

#[tauri::command(async)]
pub fn get_file_classification_board(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request =
        crate::commands::protobuf::decode::<wire::GetFileClassificationBoardRequest>(&request);
    let app_state = state.inner().clone();
    let source_runtime = analysis_service::AnalysisSourceReadRuntime::with_bitlocker_runtime(
        app_state.bitlocker_runtime().clone(),
    );
    async move {
        let result = match request {
            Ok(request)
                if !request.data_source_id.is_empty()
                    && request
                        .sample_size
                        .is_none_or(|value| (1..=5000).contains(&value)) =>
            {
                let data_source_id = DataSourceId(request.data_source_id);
                let magic_read_limit = request.sample_size.unwrap_or(300);
                run_read_case_command(app_state, move |case_conn, active| {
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
            Ok(_) => Err(CommandError::invalid_input(
                "classification request is invalid",
            )),
            Err(error) => Err(error),
        };
        Response::new(transport::classification::response(result))
    }
}
