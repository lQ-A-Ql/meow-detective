mod codec;

use app_services::application_log_service::ApplicationLogService;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::application::logs::v1 as wire, CommandError};

#[tauri::command(async)]
pub fn read_application_logs(
    logs: State<'_, ApplicationLogService>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request =
        super::protobuf::decode::<wire::ReadLogsRequest>(&request).and_then(codec::read_request);
    let logs = logs.inner().clone();
    async move {
        let result = tauri::async_runtime::spawn_blocking(move || {
            logs.read(request?)
                .map_err(CommandError::from_typed_service_error)
        })
        .await
        .map_err(CommandError::from_join_error)
        .and_then(|result| result);
        Response::new(codec::read_response(result))
    }
}

#[tauri::command(async)]
pub fn get_application_log(
    logs: State<'_, ApplicationLogService>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = super::protobuf::decode::<wire::GetLogRequest>(&request);
    let logs = logs.inner().clone();
    async move {
        let result = tauri::async_runtime::spawn_blocking(move || {
            let request = request?;
            logs.record(&request.session_id, request.sequence)
                .map_err(CommandError::from_typed_service_error)
        })
        .await
        .map_err(CommandError::from_join_error)
        .and_then(|result| result);
        Response::new(codec::record_response(result))
    }
}

#[tauri::command(async)]
pub fn reopen_application_log_writer(
    logs: State<'_, ApplicationLogService>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let request = super::protobuf::decode::<wire::ReopenLogWriterRequest>(&request);
    let logs = logs.inner().clone();
    async move {
        let result = tauri::async_runtime::spawn_blocking(move || {
            request?;
            logs.reopen_writer()
                .map_err(CommandError::from_typed_service_error)
        })
        .await
        .map_err(CommandError::from_join_error)
        .and_then(|result| result);
        Response::new(codec::writer_response(result))
    }
}
