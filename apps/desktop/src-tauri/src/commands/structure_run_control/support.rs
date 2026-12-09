use std::sync::Arc;

use source_kernel::active_case::ActiveCase;
use structure_runtime::structure_run_control_service::StructureRunControlService;
use structure_runtime::structure_runtime::RuntimeCapabilityPort;
use transport::CommandError;

use crate::state::case_access::ActiveCaseSnapshot;
use crate::state::AppState;

pub(super) fn capabilities(
    state: &AppState,
    case_id: &str,
) -> Result<Arc<dyn RuntimeCapabilityPort>, CommandError> {
    let app = state
        .app_handle()
        .ok_or_else(|| CommandError::internal("Application handle is unavailable"))?;
    let events = Arc::new(crate::commands::import::events::TauriImportEventSink::new(
        &app, case_id,
    ));
    Ok(Arc::new(
        state
            .structure_run_capabilities()
            .with_import_events(events.clone())
            .with_processing_progress(events.clone())
            .with_application_events(events),
    ))
}

pub(super) async fn execute<T: Send + 'static>(
    state: AppState,
    expected: ActiveCaseSnapshot,
    operation: impl FnOnce(&StructureRunControlService, &ActiveCase) -> Result<T, CommandError>
        + Send
        + 'static,
) -> Result<T, CommandError> {
    tauri::async_runtime::spawn_blocking(move || {
        state.with_active_case(&expected, |active| {
            operation(state.structure_run_controls(), active)
        })
    })
    .await
    .map_err(CommandError::from_join_error)?
}
