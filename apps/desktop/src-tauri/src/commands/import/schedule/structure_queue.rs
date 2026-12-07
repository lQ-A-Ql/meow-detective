use super::super::events::TauriImportEventSink;
use crate::state::TaskManager;
use app_services::import::ImportTask;
use app_services::import_job_coordinator::ImportSubmissionEvents;
use source_kernel::{
    active_case::ActiveCase,
    task_runtime::{TaskRegistrationError, TaskScope},
};
use std::sync::{atomic::AtomicBool, Arc};
use structure_runtime::structure_run_control_service::registration_failed;
use tauri::AppHandle;
use transport::{dto::StructureRunSubmissionResultDto, CommandError};

pub(super) struct StructureImportSchedule<'a> {
    pub task: ImportTask,
    pub active: &'a ActiveCase,
    pub app: Option<AppHandle>,
    pub tasks: Arc<TaskManager>,
    pub capabilities: Arc<app_services::structure_run_capabilities::StructureRunCapabilityPort>,
}

pub(super) fn schedule(
    request: StructureImportSchedule<'_>,
) -> Result<StructureRunSubmissionResultDto, CommandError> {
    let state = request.task.state;
    let owner = request.task.owner;
    let job_id = request.task.job_id;
    let response = StructureRunSubmissionResultDto {
        run_id: owner.key.run_id.clone(),
        attempt_id: owner.attempt_id.clone(),
        state: serde_json::from_value(serde_json::json!(state.as_str()))
            .map_err(CommandError::from_service_error)?,
    };
    let events = request
        .app
        .as_ref()
        .map(|app| TauriImportEventSink::new(app, &request.active.meta.id.0));
    if !request.task.replayed {
        if let Some(events) = &events {
            events.created(&job_id, "Import data source");
        }
    }
    if state != domain::structure::RunState::Queued || request.tasks.is_running(&job_id.0) {
        return Ok(response);
    }
    let capabilities = if let Some(events) = events {
        let sink = Arc::new(events);
        Arc::new(
            request
                .capabilities
                .with_import_events(sink.clone())
                .with_processing_progress(sink),
        )
    } else {
        request.capabilities
    };
    let background = super::super::structure_background::StructureImportJob {
        cancellation: Some(
            request
                .tasks
                .cancellation_scope(&job_id.0, &owner.attempt_id),
        ),
        database: request.active.db_path(),
        case_root: request.active.case_root.clone(),
        case_id: request.active.meta.id.clone(),
        job_id: job_id.clone(),
        owner: owner.clone(),
        capabilities,
    };
    let cancel = Arc::new(AtomicBool::new(false));
    let worker_cancel = cancel.clone();
    match request.tasks.spawn_scoped(
        job_id.0.clone(),
        TaskScope::case(&request.active.meta.id.0, &job_id.0),
        cancel,
        move || {
            super::super::structure_background::execute(background, worker_cancel, request.app)
                .map_err(|error| error.message)
        },
    ) {
        Ok(()) | Err(TaskRegistrationError::DuplicateTaskId(_)) => Ok(response),
        Err(error) => {
            let connection =
                source_kernel::connection::open_existing_case_db(&request.active.db_path())
                    .map_err(source_kernel::connection::command_error_from_db)?;
            registration_failed(&connection, &owner, &job_id)
                .map_err(CommandError::from_typed_service_error)?;
            Err(CommandError::from_service_error(error))
        }
    }
}
