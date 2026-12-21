use crate::commands::command_support::{run_bound_case_read_command, run_bound_case_write_command};
use crate::post_import_scheduler::cancel_source;
use crate::post_import_scheduler::retry_admission;
use crate::state::require_case;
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
            .and_then(transport::capability::matrix_request)
            .and_then(|case_id| require_case(state.inner(), &case_id));
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok(active) => {
                run_bound_case_read_command(state, active, |connection, active| {
                    capability_service::derive_capability_matrix(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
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
        .and_then(transport::capability::request)
        .and_then(|(case_id, source, kind)| {
            Ok((
                require_case(state.inner(), &case_id)?,
                source,
                schedulable(kind)?,
            ))
        });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((active, source, kind)) => {
                let scheduler_state = state.clone();
                run_bound_case_write_command(state, active, move |connection, active| {
                    capability_service::ensure_source_belongs(connection, &active.meta.id, &source)
                        .map_err(CommandError::from_typed_service_error)?;
                    match retry_admission(
                        &scheduler_state,
                        Some(&app),
                        connection,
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
                    capability_service::derive_capability_matrix(
                        connection,
                        &active.case_root,
                        &active.meta.id,
                    )
                    .map_err(CommandError::from_typed_service_error)
                })
                .await
            }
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
        .and_then(transport::capability::request)
        .and_then(|(case_id, source, kind)| {
            Ok((
                require_case(state.inner(), &case_id)?,
                source,
                schedulable(kind)?,
            ))
        });
    let state = state.inner().clone();
    async move {
        let result = match decoded {
            Ok((active, source, kind)) => {
                let scheduler_state = state.clone();
                run_bound_case_write_command(state, active, move |connection, active| {
                    capability_service::ensure_source_belongs(connection, &active.meta.id, &source)
                        .map_err(CommandError::from_typed_service_error)?;
                    cancel_source(
                        &scheduler_state,
                        Some(&app),
                        connection,
                        &active.meta.id.0,
                        &active.case_root,
                        &source,
                        kind,
                    )?;
                    Ok(())
                })
                .await
            }
            Err(error) => Err(error),
        };
        Response::new(transport::capability::cancel_response(result))
    }
}
