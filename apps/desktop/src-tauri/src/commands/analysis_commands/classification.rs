use app_services::analysis as analysis_service;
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
            .and_then(transport::classification::request)
            .and_then(|(case_id, source_id, sample_size)| {
                Ok((
                    require_case(state.inner(), &case_id)?,
                    source_id,
                    sample_size,
                ))
            });
    let app_state = state.inner().clone();
    let source_runtime = analysis_service::AnalysisSourceReadRuntime::with_bitlocker_runtime(
        app_state.bitlocker_runtime().clone(),
    );
    async move {
        let result = match request {
            Ok((active, data_source_id, magic_read_limit)) => {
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
