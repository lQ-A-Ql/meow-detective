use super::command_support::get_case_read_connection;
use crate::state::require_active_case;
use crate::{
    analysis_task_jobs::{self, AnalysisTaskOutcome, AnalysisTaskRequest},
    state::AppState,
};
use tauri::{
    ipc::{Request, Response},
    AppHandle, State,
};
use transport::{proto::meow::report::v1 as wire, CommandError};

#[cfg(test)]
#[path = "../../tests/unit/commands/report_proto.rs"]
mod tests;

#[tauri::command(async)]
pub fn get_report_history(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = super::protobuf::decode_body::<wire::GetReportHistoryRequest>(request.body());
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(request) => tauri::async_runtime::spawn_blocking(move || {
                let active = require_active_case(&state)?;
                if active.case_id != request.case_id {
                    return Err(CommandError::conflict("案件已经切换"));
                }
                let connection = get_case_read_connection(&state)?;
                app_services::investigation::get_report_history(
                    connection.session(),
                    &request.case_id,
                )
                .map_err(CommandError::from_typed_service_error)
            })
            .await
            .map_err(CommandError::from_join_error)
            .and_then(|value| value),
            Err(error) => Err(error),
        };
        Response::new(transport::report::history_response(result))
    }
}

#[tauri::command(async)]
pub fn export_report(
    app: AppHandle,
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = super::protobuf::decode_body::<wire::ExportReportRequest>(request.body())
        .and_then(transport::report::export_request);
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(request) => tauri::async_runtime::spawn_blocking(move || {
                let active = require_active_case(&state)?;
                if request.case_id != active.case_id {
                    return Err(CommandError::conflict("案件已经切换"));
                }
                let case_id = active.case_id.clone();
                let case_root = active.case_root.clone();
                let source_id = request.data_source_id.clone();
                analysis_task_jobs::run_task_with_outcome(
                    &state,
                    &app,
                    AnalysisTaskRequest {
                        case_id: &case_id,
                        case_root: &case_root,
                        data_source_id: source_id.as_deref(),
                        kind: "Report export",
                    },
                    move |connection, cancel, job| {
                        let result = app_services::investigation::export_report_for_job(
                            app_services::investigation::ReportExportContext {
                                connection,
                                case: &active.meta,
                                case_root: &active.case_root,
                                request: &request,
                                cancel: &cancel,
                            },
                            job,
                        )
                        .map_err(CommandError::from_typed_service_error)?;
                        Ok(AnalysisTaskOutcome::published(result))
                    },
                )
            })
            .await
            .map_err(CommandError::from_join_error)
            .and_then(|value| value),
            Err(error) => Err(error),
        };
        Response::new(transport::report::export_response(result))
    }
}

#[tauri::command(async)]
pub fn save_report(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = super::protobuf::decode_body::<wire::SaveReportRequest>(request.body())
        .and_then(transport::report::save_request);
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(request) => tauri::async_runtime::spawn_blocking(move || {
                let active = require_active_case(&state)?;
                if request.case_id != active.case_id {
                    return Err(CommandError::conflict("案件已经切换"));
                }
                let connection = get_case_read_connection(&state)?;
                app_services::investigation::save_report_for_case(
                    connection.session(),
                    &active.case_root,
                    &request,
                )
                .map_err(CommandError::from_typed_service_error)
            })
            .await
            .map_err(CommandError::from_join_error)
            .and_then(|value| value),
            Err(error) => Err(error),
        };
        Response::new(transport::report::save_response(result))
    }
}
