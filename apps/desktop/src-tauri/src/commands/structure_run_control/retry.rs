use std::sync::Arc;

use structure_runtime::structure_runtime::RuntimeCapabilityPort;
use tauri::State;
use transport::{
    dto::{StructureRunRetryRequestDto, StructureRunSubmissionResultDto},
    CommandError,
};

use crate::state::AppState;

#[tauri::command]
pub async fn retry_structure_run(
    state: State<'_, AppState>,
    request: StructureRunRetryRequestDto,
) -> Result<StructureRunSubmissionResultDto, CommandError> {
    let app = state
        .inner()
        .app_handle()
        .ok_or_else(|| CommandError::internal("Application handle is unavailable"))?;
    let events = Arc::new(crate::commands::import::events::TauriImportEventSink::new(
        &app,
    ));
    let capabilities: Arc<dyn RuntimeCapabilityPort> = Arc::new(
        state
            .inner()
            .structure_run_capabilities
            .with_import_events(events.clone())
            .with_processing_progress(events),
    );
    super::support::execute(state.inner().clone(), move |service, active| {
        service
            .retry_with_capabilities(active, &request, capabilities)
            .map_err(CommandError::from_typed_service_error)
    })
    .await
}
