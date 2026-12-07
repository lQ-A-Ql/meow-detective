use super::support;
use crate::commands::command_support::{write_emulation_audit_log, EmulationAuditEvent};
use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{emulation as codec, proto::meow::emulation::v1 as wire, CommandError};

#[tauri::command(async)]
pub fn prepare_emulation(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        crate::commands::protobuf::decode::<wire::PrepareRequest>(&request).and_then(|input| {
            let active = support::case(&state, &input.case_id)?;
            let options = support::options(&input)?;
            Ok((active, input, options))
        });
    let state = state.inner().clone();
    support::run(
        "prepare",
        move || {
            let (active, input, options) = decoded?;
            let connection = state
                .get_connection()
                .map_err(CommandError::from_service_error)?;
            let recovery = input.recovery_iso_path.map(std::path::PathBuf::from);
            let status = state
                .emulation_registry
                .prepare_session(
                    &connection,
                    &active.case_root,
                    &active.meta.id,
                    &domain::DataSourceId(input.data_source_id),
                    recovery.as_deref(),
                    options,
                )
                .map_err(CommandError::from_typed_service_error)?;
            audit(&state, EmulationAuditEvent::Prepare, &status);
            Ok(support::status(status))
        },
        codec::session_response,
    )
}

#[tauri::command(async)]
pub fn launch_emulation(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        crate::commands::protobuf::decode::<wire::SessionRequest>(&request).and_then(|input| {
            Ok((
                support::session(&state, &input.case_id, &input.session_id)?,
                input,
            ))
        });
    let state = state.inner().clone();
    support::run(
        "launch",
        move || {
            let (_active, input) = decoded?;
            let status = state
                .emulation_registry
                .launch(&input.session_id)
                .map_err(CommandError::from_typed_service_error)?;
            audit(&state, EmulationAuditEvent::Launch, &status);
            Ok(support::status(status))
        },
        codec::session_response,
    )
}

#[tauri::command(async)]
pub fn get_emulation_status(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        crate::commands::protobuf::decode::<wire::SessionRequest>(&request).and_then(|input| {
            Ok((
                support::session(&state, &input.case_id, &input.session_id)?,
                input,
            ))
        });
    let state = state.inner().clone();
    support::run(
        "status",
        move || {
            let (_active, input) = decoded?;
            state
                .emulation_registry
                .status(&input.session_id)
                .map(support::status)
                .map_err(CommandError::from_typed_service_error)
        },
        codec::session_response,
    )
}

#[tauri::command(async)]
pub fn list_emulation_sessions(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded = crate::commands::protobuf::decode::<wire::ListSessionsRequest>(&request)
        .and_then(|input| support::case(&state, &input.case_id));
    let state = state.inner().clone();
    support::run(
        "list",
        move || {
            let active = decoded?;
            state
                .emulation_registry
                .list_for_case(&active.case_id)
                .map(|items| wire::Sessions {
                    items: items.into_iter().map(support::status).collect(),
                })
                .map_err(CommandError::from_typed_service_error)
        },
        codec::list_response,
    )
}

#[tauri::command(async)]
pub fn release_emulation(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        crate::commands::protobuf::decode::<wire::SessionRequest>(&request).and_then(|input| {
            Ok((
                support::session(&state, &input.case_id, &input.session_id)?,
                input,
            ))
        });
    let state = state.inner().clone();
    support::run(
        "release",
        move || {
            let (_active, input) = decoded?;
            let status = state
                .emulation_registry
                .release(&input.session_id)
                .map_err(CommandError::from_typed_service_error)?;
            audit(&state, EmulationAuditEvent::Release, &status);
            Ok(support::status(status))
        },
        codec::session_response,
    )
}

fn audit(
    state: &AppState,
    event: EmulationAuditEvent,
    status: &crate::emulation_registry::EmulationSessionStatus,
) {
    write_emulation_audit_log(
        state,
        event,
        &status.session_id,
        &status.data_source_id,
        &format!("{:?}", status.state),
    );
}
