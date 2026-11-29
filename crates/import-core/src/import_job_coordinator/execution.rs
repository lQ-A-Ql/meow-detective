use super::{completion, ImportOutcome, SourceImportRequest};
use crate::import_pipeline::{execute_import_job, ImportJobOptions};
use crate::import_scheduler::{global_import_admission, ImportAdmissionError};
use persistence_sqlite::repositories::job_repo::JobRepo;
use source_kernel::connection::command_error_from_db;
use transport::CommandError;

pub fn run_source_import(request: SourceImportRequest<'_>) -> Result<ImportOutcome, CommandError> {
    let repo = JobRepo::new(request.connection);
    let job_id = request.job_id;
    let cancel = request.cancel_token;
    completion::finish(&repo, job_id, cancel, execute(request))
}

fn execute(request: SourceImportRequest<'_>) -> Result<String, CommandError> {
    let _admission = global_import_admission()
        .acquire(request.scheduling.admission_request(), request.cancel_token)
        .map_err(|error| match error {
            ImportAdmissionError::Cancelled => {
                CommandError::cancelled("Import admission cancelled")
            }
            ImportAdmissionError::TimedOut => CommandError::timeout("Import admission timed out"),
        })?;
    let repo = JobRepo::new(request.connection);
    if !repo.start(request.job_id).map_err(command_error_from_db)? {
        return Err(CommandError::cancelled("Import cancelled before execution"));
    }
    if let Some(events) = request.event_sink {
        events.job_progress(&request.job_id.0, 5, "Import started");
    }
    execute_import_job(
        request.connection,
        request.case_id,
        request.case_root,
        request.import_config,
        request.job_id,
        ImportJobOptions {
            projection_policy: Default::default(),
            event_sink: request.event_sink,
            cancel_token: request.cancel_token,
            max_import_workers: Some(request.scheduling.import_workers),
            max_analysis_workers: Some(request.scheduling.analysis_workers),
            analysis_mode: request.analysis_mode,
            defer_linux_artifacts: request.defer_linux_artifacts,
        },
    )
}
