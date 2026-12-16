use crate::state::case_access::require_case;
use crate::{
    commands::command_support::{get_case_connection, run_bound_case_read_command},
    state::AppState,
};
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::sources::v1 as wire, CommandError};

#[tauri::command(async)]
pub fn get_case_metrics(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = crate::commands::protobuf::decode::<wire::GetCaseMetricsRequest>(&request)
        .and_then(|input| require_case(state.inner(), &input.case_id));
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok(active) => {
                run_bound_case_read_command(state, active, |conn, active| {
                    app_services::case_service::get_case_metrics_for_case(
                        conn,
                        &active.case_root,
                        &active.meta.id,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::sources::metrics_response(result))
    }
}

#[tauri::command(async)]
pub fn get_recent_objects(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = crate::commands::protobuf::decode::<wire::GetRecentObjectsRequest>(&request)
        .and_then(|input| require_case(state.inner(), &input.case_id));
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok(active) => {
                run_bound_case_read_command(state, active, |conn, active| {
                    app_services::evidence::recent(conn, &active.case_root, &active.meta.id)
                        .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::sources::recent_response(result))
    }
}

#[tauri::command(async)]
pub fn get_data_sources(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = crate::commands::protobuf::decode::<wire::GetDataSourcesRequest>(&request)
        .and_then(|input| require_case(state.inner(), &input.case_id));
    let state = state.inner().clone();
    async move {
        let result = match input {
            Ok(active) => {
                run_bound_case_read_command(state, active, |conn, active| {
                    app_services::evidence::sources(conn, &active.case_root, &active.meta.id)
                        .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::sources::sources_response(result))
    }
}

#[tauri::command(async)]
pub fn rename_data_source(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let input = crate::commands::protobuf::decode::<wire::RenameDataSourceRequest>(&request)
        .and_then(|input| {
            Ok((
                require_case(state.inner(), &input.case_id)?,
                transport::cases::source_id(input.data_source_id)?,
                transport::cases::case_name(input.name)?,
            ))
        });
    let state = state.inner().clone();
    async move {
        let result = tauri::async_runtime::spawn_blocking(move || {
            let (_active, source_id, name) = input?;
            let mut conn = get_case_connection(&state)?;
            app_services::evidence::rename(conn.session_mut(), &source_id, &name)
                .map_err(CommandError::from_typed_service_error)
        })
        .await
        .map_err(CommandError::from_join_error)
        .and_then(|result| result);
        Response::new(transport::sources::rename_response(result))
    }
}
