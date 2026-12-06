use super::super::events::TauriImportEventSink;
use crate::state::TaskManager;
use app_services::{
    active_case::ActiveCase,
    cluster_service::LinuxEvidenceSetImportPlan,
    import_analysis::ImportAnalysisMode,
    import_job_coordinator::ImportSubmissionEvents,
    import_precheck::ImportSourceConfig,
    task_runtime::{TaskRegistrationError, TaskScope},
};
use std::sync::{atomic::AtomicBool, Arc};
use structure_runtime::structure_import_service::{submit_import_job, ImportJobRequest};
use tauri::AppHandle;
use transport::{dto::StructureRunSubmissionResultDto, CommandError};

pub(super) struct StructureImportSchedule<'a> {
    pub client_request_key: String,
    pub input_sha256: String,
    pub active: &'a ActiveCase,
    pub sources: Vec<ImportSourceConfig>,
    pub evidence_set: Option<LinuxEvidenceSetImportPlan>,
    pub app: Option<AppHandle>,
    pub tasks: Arc<TaskManager>,
    pub capabilities: Arc<app_services::structure_run_capabilities::StructureRunCapabilityPort>,
    pub max_import_workers: Option<usize>,
    pub max_analysis_workers: Option<usize>,
    pub analysis_mode: ImportAnalysisMode,
}

pub(super) fn schedule(
    request: StructureImportSchedule<'_>,
) -> Result<StructureRunSubmissionResultDto, CommandError> {
    let connection = app_services::connection::open_existing_case_db(&request.active.db_path())
        .map_err(app_services::connection::command_error_from_db)?;
    let creation = submit_import_job(ImportJobRequest {
        connection: &connection,
        root: &request.active.case_root,
        case_id: &request.active.meta.id,
        request_key: &request.client_request_key,
        input_sha256: &request.input_sha256,
        sources: request.sources,
        evidence_set: request.evidence_set.as_ref(),
        analysis_mode: request.analysis_mode,
        max_import_workers: request.max_import_workers,
        max_analysis_workers: request.max_analysis_workers,
    })
    .map_err(CommandError::from_typed_service_error)?;
    let run = creation.run;
    let owner = run.registration.owner.clone();
    let job_id = domain::JobId(
        run.registration
            .job_id
            .clone()
            .ok_or_else(|| CommandError::internal("Import job is missing"))?,
    );
    let response = StructureRunSubmissionResultDto {
        run_id: owner.key.run_id.clone(),
        attempt_id: owner.attempt_id.clone(),
        state: serde_json::from_value(serde_json::json!(run.state.as_str()))
            .map_err(CommandError::from_service_error)?,
    };
    let events = request.app.as_ref().map(TauriImportEventSink::new);
    if creation.created {
        if let Some(events) = &events {
            events.created(&job_id, "Import data source");
        }
    }
    if run.state != domain::structure::RunState::Queued || request.tasks.is_running(&job_id.0) {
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
            structure_runtime::structure_run_control_service::registration_failed(
                &connection,
                &owner,
                &job_id,
            )
            .map_err(CommandError::from_typed_service_error)?;
            Err(CommandError::from_service_error(error))
        }
    }
}
