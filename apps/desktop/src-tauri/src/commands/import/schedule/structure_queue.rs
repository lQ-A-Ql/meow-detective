use std::sync::Arc;

use app_services::{
    active_case::ActiveCase,
    cluster_service::LinuxEvidenceSetImportPlan,
    import_analysis::ImportAnalysisMode,
    import_job_coordinator::{
        submit_prepared, ImportSubmission, ImportSubmissionEvents, PreparedImport,
    },
    import_precheck::ImportSourceConfig,
};
use structure_runtime::structure_import_service::{
    submit_structure_import, StructureImportRequest,
};
use tauri::AppHandle;
use transport::{dto::StructureRunSubmissionResultDto, CommandError};

use crate::state::TaskManager;

use super::super::events::TauriImportEventSink;

pub(super) struct StructureImportSchedule<'a> {
    pub client_request_key: String,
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
    let case_id = request.active.meta.id.clone();
    let case_root = request.active.case_root.clone();
    let database = request.active.db_path();
    let events = request.app.as_ref().map(TauriImportEventSink::new);
    let app = request.app.clone();
    submit_prepared(
        ImportSubmission {
            connection: &connection,
            case_id: &case_id,
            tasks: &request.tasks,
            kind: "Import data source",
            detail: "Preparing import",
            events: events
                .as_ref()
                .map(|events| events as &dyn ImportSubmissionEvents),
        },
        |job, cancel| {
            let run = submit_structure_import(StructureImportRequest {
                connection: &connection,
                case_root: &case_root,
                case_id: &case_id,
                job_id: &job,
                client_request_key: &request.client_request_key,
                sources: request.sources,
                evidence_set: request.evidence_set.as_ref(),
                max_import_workers: request.max_import_workers,
                max_analysis_workers: request.max_analysis_workers,
                analysis_mode: request.analysis_mode,
            })
            .map_err(CommandError::from_typed_service_error)?;
            let owner = run.run.registration.owner;
            let response = StructureRunSubmissionResultDto {
                run_id: owner.key.run_id.clone(),
                attempt_id: owner.attempt_id.clone(),
                state: transport::dto::StructureRunStateDto::Queued,
            };
            let capabilities = if let Some(events) = &events {
                let sink = Arc::new(events.clone());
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
                cancellation: Some(request.tasks.cancellation_scope(&job.0, &owner.attempt_id)),
                database,
                case_root,
                case_id: case_id.clone(),
                job_id: job,
                owner: owner.clone(),
                capabilities,
            };
            let failure_connection = &connection;
            let failure_owner = owner;
            let failure_job = background.job_id.clone();
            Ok(PreparedImport {
                result: response,
                work: move || {
                    super::super::structure_background::execute(background, cancel, app)
                        .map_err(|error| error.message)
                },
                registration_failed: move || {
                    structure_runtime::structure_run_control_service::registration_failed(
                        failure_connection,
                        &failure_owner,
                        &failure_job,
                    )
                    .map_err(CommandError::from_typed_service_error)
                },
            })
        },
    )
}
