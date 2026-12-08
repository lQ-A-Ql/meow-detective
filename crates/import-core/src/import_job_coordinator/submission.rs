use domain::{CaseId, JobId};
use persistence_sqlite::repositories::job_repo::JobRepo;
use source_kernel::task_runtime::{TaskManager, TaskScope};
use std::sync::{atomic::AtomicBool, Arc};
use transport::CommandError;

pub trait ImportSubmissionEvents {
    fn created(&self, job: &JobId, kind: &str);
}

pub struct ImportSubmission<'a> {
    pub connection: &'a rusqlite::Connection,
    pub case_id: &'a CaseId,
    pub tasks: &'a TaskManager,
    pub kind: &'a str,
    pub detail: &'a str,
    pub events: Option<&'a dyn ImportSubmissionEvents>,
}

pub struct PreparedImport<T, F, G> {
    pub result: T,
    pub work: F,
    pub registration_failed: G,
}

pub fn submit_prepared<T, F, G>(
    request: ImportSubmission<'_>,
    build: impl FnOnce(JobId, Arc<AtomicBool>) -> Result<PreparedImport<T, F, G>, CommandError>,
) -> Result<T, CommandError>
where
    F: FnOnce() -> Result<(), String> + Send + 'static,
    G: FnOnce() -> Result<(), CommandError>,
{
    let repo = JobRepo::new(request.connection);
    let job = repo
        .create(&request.case_id.0, request.kind)
        .map_err(CommandError::from_typed_service_error)?;
    repo.update_progress(&job, 1, request.detail)
        .map_err(CommandError::from_typed_service_error)?;
    if let Some(events) = request.events {
        events.created(&job, request.kind);
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let prepared = match build(job.clone(), Arc::clone(&cancel)) {
        Ok(prepared) => prepared,
        Err(error) => {
            repo.fail(&job, &error.message)
                .map_err(CommandError::from_typed_service_error)?;
            return Err(error);
        }
    };
    if let Err(error) = request.tasks.spawn_scoped(
        job.0.clone(),
        TaskScope::case(&request.case_id.0, &job.0),
        cancel,
        prepared.work,
    ) {
        let detail = format!("Import task registration failed: {error}");
        (prepared.registration_failed)()?;
        return Err(CommandError::internal(detail));
    }
    Ok(prepared.result)
}
