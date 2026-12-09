use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{mcp_management, proto::meow::mcp::v1 as wire, CommandError};

use super::super::protobuf;

#[tauri::command]
pub fn get_mcp_host_status(state: State<'_, AppState>, request: Request<'_>) -> Response {
    let result = protobuf::decode::<wire::GetHostStatusRequest>(&request).and_then(|_| {
        state
            .mcp_host()
            .status()
            .map_err(CommandError::from_typed_service_error)
    });
    Response::new(mcp_management::status_response(result))
}

#[tauri::command(async)]
pub fn set_mcp_host_settings(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = protobuf::decode::<wire::SetHostSettingsRequest>(&request)
        .and_then(mcp_management::settings);
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok(settings) => state
                .mcp_host()
                .configure(state.clone(), settings)
                .await
                .map_err(CommandError::from_typed_service_error),
            Err(error) => Err(error),
        };
        Response::new(mcp_management::status_response(result))
    }
}

#[tauri::command]
pub fn list_mcp_host_tools(request: Request<'_>) -> Response {
    let result = protobuf::decode::<wire::ListHostToolsRequest>(&request)
        .map(|_| app_services::mcp_host_service::tool_catalog());
    Response::new(mcp_management::tools_response(result))
}

#[tauri::command(async)]
pub fn call_mcp_host_tool(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = protobuf::decode::<wire::CallHostToolRequest>(&request)
        .and_then(mcp_management::call_request);
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok(input) => {
                let name = input.name.clone();
                Ok((name, crate::mcp_host::call_tool(state, input).await))
            }
            Err(error) => Err(error),
        };
        Response::new(mcp_management::call_response(result))
    }
}
