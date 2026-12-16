use crate::commands::command_support::{get_case_connection, get_case_read_connection};
use crate::post_import_scheduler::cancel_source;
use crate::post_import_scheduler::retry_admission;
use crate::state::require_active_case;
use crate::state::AppState;
use app_services::cases as capability_service;
use app_services::import::ExecutableCapability as QueuedCapability;
use app_services::import::RetryOutcome as Admission;
use domain::capability::CapabilityKind;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{proto::meow::capability::v1 as wire, CommandError};

#[tauri::command(async)]
pub fn get_source_capabilities(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        super::protobuf::decode_body::<wire::GetSourceCapabilitiesRequest>(request.body())
            .and_then(transport::capability::matrix_request);
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(case_id) => tauri::async_runtime::spawn_blocking(move || {
                let active = require_active_case(&state)?;
                if active.case_id != case_id {
                    return Err(CommandError::conflict("案件已经切换"));
                }
                let connection = get_case_read_connection(&state)?;
                capability_service::derive_capability_matrix(
                    connection.session(),
                    &active.case_root,
                    &active.meta.id,
                )
                .map_err(CommandError::from_typed_service_error)
            })
            .await
            .map_err(CommandError::from_join_error)
            .and_then(|value| value),
            Err(error) => Err(error),
        };
        Response::new(transport::capability::matrix_response(result))
    }
}

fn schedulable(kind: CapabilityKind) -> Result<QueuedCapability, CommandError> {
    QueuedCapability::parse(kind.as_str())
        .ok_or_else(|| CommandError::invalid_input("capability has no executable task"))
}

#[tauri::command(async)]
pub fn retry_source_capability(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = super::protobuf::decode_body::<wire::SourceCapabilityRequest>(request.body())
        .and_then(transport::capability::request);
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((case_id, source, kind)) => tauri::async_runtime::spawn_blocking(move || {
                let active = require_active_case(&state)?;
                if active.case_id != case_id {
                    return Err(CommandError::conflict("案件已经切换"));
                }
                let kind = schedulable(kind)?;
                let connection = get_case_connection(&state)?;
                capability_service::ensure_source_belongs(
                    connection.session(),
                    &active.meta.id,
                    &source,
                )
                .map_err(CommandError::from_typed_service_error)?;
                match retry_admission(
                    &state,
                    Some(&app),
                    &active.meta.id.0,
                    &active.case_root,
                    &source,
                    kind,
                )? {
                    Admission::Accepted => {}
                    Admission::AlreadyActive => {
                        return Err(CommandError::conflict(
                            "capability rebuild already in progress",
                        ))
                    }
                    Admission::Full => {
                        return Err(CommandError::conflict(
                            "retry queue for this case is full; try again shortly",
                        ))
                    }
                }
                let read = get_case_read_connection(&state)?;
                capability_service::derive_capability_matrix(
                    read.session(),
                    &active.case_root,
                    &active.meta.id,
                )
                .map_err(CommandError::from_typed_service_error)
            })
            .await
            .map_err(CommandError::from_join_error)
            .and_then(|value| value),
            Err(error) => Err(error),
        };
        Response::new(transport::capability::matrix_response(result))
    }
}

#[tauri::command(async)]
pub fn cancel_source_capability(
    state: State<'_, AppState>,
    app: tauri::AppHandle,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = super::protobuf::decode_body::<wire::SourceCapabilityRequest>(request.body())
        .and_then(transport::capability::request);
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((case_id, source, kind)) => tauri::async_runtime::spawn_blocking(move || {
                let active = require_active_case(&state)?;
                if active.case_id != case_id {
                    return Err(CommandError::conflict("案件已经切换"));
                }
                let kind = schedulable(kind)?;
                let connection = get_case_connection(&state)?;
                capability_service::ensure_source_belongs(
                    connection.session(),
                    &active.meta.id,
                    &source,
                )
                .map_err(CommandError::from_typed_service_error)?;
                cancel_source(
                    &state,
                    Some(&app),
                    &active.meta.id.0,
                    &active.case_root,
                    &source,
                    kind,
                )?;
                Ok(())
            })
            .await
            .map_err(CommandError::from_join_error)
            .and_then(|value| value),
            Err(error) => Err(error),
        };
        Response::new(transport::capability::cancel_response(result))
    }
}
