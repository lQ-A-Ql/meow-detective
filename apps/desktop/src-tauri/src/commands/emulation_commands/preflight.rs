use tauri::State;
use transport::CommandError;

use crate::commands::command_support::require_active_case;
use crate::commands::emulation_commands::worker::run_emulation_blocking;
use crate::state::AppState;

#[tauri::command]
pub async fn get_emulation_preflight(
    state: State<'_, AppState>,
    data_source_id: String,
) -> Result<transport::dto::EmulationPreflightDto, CommandError> {
    if data_source_id.trim().is_empty() {
        return Err(CommandError::invalid_input("data source id is required"));
    }
    let app_state = state.inner().clone();
    run_emulation_blocking("preflight", move || {
        let _access = app_state.case_access()?;
        let active = require_active_case(&app_state)?;
        let connection = source_kernel::connection::open_existing_case_read_only(
            &active.case_root.join("app.db"),
        )
        .map_err(CommandError::from_service_error)?;
        let mut preflight = source_reconstruction::mount_service::emulation_preflight(
            &connection,
            &active.case_root,
            &active.meta.id,
            &domain::DataSourceId(data_source_id),
        )
        .map_err(CommandError::from_typed_service_error)?;
        preflight.maintenance_tool_available =
            crate::emulation_registry::maintenance_tool_available();
        Ok(preflight)
    })
    .await
}
