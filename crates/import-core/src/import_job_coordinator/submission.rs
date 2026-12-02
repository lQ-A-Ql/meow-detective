use domain::{CaseId, JobId};
use persistence_sqlite::repositories::job_repo::JobRepo;
use source_kernel::{
    connection::command_error_from_db,
    task_runtime::{TaskManager, TaskScope},
};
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

pub fn submit<F>(
    request: ImportSubmission<'_>,
    build: impl FnOnce(JobId, Arc<AtomicBool>) -> F,
) -> Result<String, CommandError>
where
    F: FnOnce() -> Result<(), String> + Send + 'static,
{
    submit_prepared(request, move |job, cancel| {
        let id = job.0.clone();
        Ok((id, build(job, cancel)))
    })
}

pub fn submit_prepared<T, F>(
    request: ImportSubmission<'_>,
    build: impl FnOnce(JobId, Arc<AtomicBool>) -> Result<(T, F), CommandError>,
) -> Result<T, CommandError>
where
    F: FnOnce() -> Result<(), String> + Send + 'static,
{
    let repo = JobRepo::new(request.connection);
    let job = repo
        .create(&request.case_id.0, request.kind)
        .map_err(command_error_from_db)?;
    repo.update_progress(&job, 1, request.detail)
        .map_err(command_error_from_db)?;
    if let Some(events) = request.events {
        events.created(&job, request.kind);
    }
    let cancel = Arc::new(AtomicBool::new(false));
    let (result, work) = match build(job.clone(), Arc::clone(&cancel)) {
        Ok(prepared) => prepared,
        Err(error) => {
            repo.fail(&job, &error.message)
                .map_err(command_error_from_db)?;
            return Err(error);
        }
    };
    if let Err(error) = request.tasks.spawn_scoped(
        job.0.clone(),
        TaskScope::case(&request.case_id.0, &job.0),
        cancel,
        work,
    ) {
        let detail = format!("Import task registration failed: {error}");
        repo.fail(&job, &detail).map_err(command_error_from_db)?;
        return Err(CommandError::internal(detail));
    }
    Ok(result)
}
