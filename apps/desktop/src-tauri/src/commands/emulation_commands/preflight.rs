use super::support;
use crate::state::AppState;
use tauri::{
    ipc::{Request, Response},
    State,
};
use transport::{emulation as codec, proto::meow::emulation::v1 as wire, CommandError};

#[tauri::command(async)]
pub fn get_emulation_preflight(
    state: State<'_, AppState>,
    request: Request<'_>,
) -> impl std::future::Future<Output = Response> + Send + 'static {
    let decoded =
        crate::commands::protobuf::decode::<wire::SourceRequest>(&request).and_then(|input| {
            if input.data_source_id.trim().is_empty() {
                return Err(CommandError::invalid_input("data source is required"));
            }
            Ok((support::case(&state, &input.case_id)?, input))
        });
    support::run(
        "preflight",
        move || {
            let (active, input) = decoded?;
            let mut connection =
                source_kernel::connection::open_existing_case_read_only(&active.db_path())
                    .map_err(CommandError::from_typed_service_error)?;
            let mut facts = emulation_services::emulation_plan::EmulationService::new(
                &mut connection,
                &active.case_root,
                &active.meta.id,
            )
            .preflight(&domain::DataSourceId(input.data_source_id))
            .map_err(CommandError::from_typed_service_error)?;
            facts.preflight.maintenance_tool_available =
                crate::emulation_registry::maintenance_tool_available();
            Ok(codec::preflight(facts.preflight))
        },
        codec::preflight_response,
    )
}
