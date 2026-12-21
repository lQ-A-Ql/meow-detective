use app_services::cases::recover_pending_case_projections;
use app_services::cases::{CaseProjectionRuntime, CaseWriteSession};
use std::{path::Path, sync::Arc};
use tauri::AppHandle;
use transport::CommandError;

use crate::state::TaskManager;

pub(crate) fn recover_pending(
    task_manager: &Arc<TaskManager>,
    app: &AppHandle,
    connection: &CaseWriteSession,
    case_id: &str,
    case_root: &Path,
) -> Result<Option<String>, CommandError> {
    recover_pending_case_projections(&runtime(task_manager, app), connection, case_id, case_root)
        .map_err(CommandError::from_typed_service_error)
}

pub(crate) fn runtime(task_manager: &Arc<TaskManager>, app: &AppHandle) -> CaseProjectionRuntime {
    CaseProjectionRuntime {
        tasks: Arc::clone(task_manager),
        events: Some(crate::post_import_scheduler::event_sink(app)),
    }
}
