use std::{
    path::Path,
    sync::{atomic::AtomicBool, mpsc, Arc},
};

use persistence_sqlite::repositories::job_repo::JobRepo;
use tauri::AppHandle;
use transport::CommandError;

use crate::{
    events::event_bridge,
    state::{AppState, TaskRegistrationError, TaskScope},
};

mod outcome;
pub(crate) use outcome::AnalysisTaskOutcome;

#[derive(Clone, Copy)]
pub(crate) struct AnalysisTaskRequest<'a> {
    pub(crate) case_id: &'a str,
    pub(crate) case_root: &'a Path,
    pub(crate) data_source_id: Option<&'a str>,
    pub(crate) kind: &'a str,
}

/// Register a long-running analysis writer with the case lifecycle manager and
/// preserve its terminal state in the durable job table.
pub(crate) fn run_with_outcome<T, F>(
    state: &AppState,
    app: &AppHandle,
    request: AnalysisTaskRequest<'_>,
    operation: F,
) -> Result<T, CommandError>
where
    T: Send + 'static,
    F: FnOnce(
            &rusqlite::Connection,
            Arc<AtomicBool>,
        ) -> Result<AnalysisTaskOutcome<T>, CommandError>
        + Send
        + 'static,
{
    let result = run_task_with_outcome(state, app, request, operation)?;
    schedule_projection_best_effort(request.case_id, || {
        crate::case_projection_jobs::schedule(
            &state.task_manager,
            app,
            request.case_id,
            request.case_root,
        )
    });
    Ok(result)
}

pub(crate) fn run_task_with_outcome<T, F>(
    state: &AppState,
    app: &AppHandle,
    request: AnalysisTaskRequest<'_>,
    operation: F,
) -> Result<T, CommandError>
where
    T: Send + 'static,
    F: FnOnce(
            &rusqlite::Connection,
            Arc<AtomicBool>,
        ) -> Result<AnalysisTaskOutcome<T>, CommandError>
        + Send
        + 'static,
{
    let db_path = request.case_root.join("app.db");
    let connection = source_kernel::connection::open_existing_case_db(&db_path)
        .map_err(source_kernel::connection::command_error_from_db)?;
    let job_repo = JobRepo::new(&connection);
    let job_id = job_repo
        .create(request.case_id, request.kind)
        .map_err(source_kernel::connection::command_error_from_db)?;
    job_repo
        .update_progress(&job_id, 1, "Queued for analysis admission")
        .map_err(source_kernel::connection::command_error_from_db)?;
    drop(connection);

    let task_id = job_id.0.clone();
    let scope = match request.data_source_id {
        Some(data_source_id) => {
            TaskScope::data_source(request.case_id, data_source_id, task_id.clone())
        }
        None => TaskScope::case(request.case_id, task_id.clone()),
    };
    let token = Arc::new(AtomicBool::new(false));
    let worker_token = Arc::clone(&token);
    let (result_tx, result_rx) = mpsc::sync_channel(1);
    let worker_app = app.clone();
    let worker_kind = request.kind.to_string();
    let worker_db_path = db_path.clone();
    let worker_job_id = task_id.clone();
    let worker_case_id = request.case_id.to_owned();
    let manager = state.task_manager.clone();
    let registration = manager.spawn_scoped(task_id.clone(), scope, token, move || {
        let result = execute_with_outcome(
            Some(&worker_app),
            &worker_db_path,
            &worker_case_id,
            &worker_job_id,
            &worker_kind,
            worker_token,
            operation,
        );
        result_tx
            .send(result)
            .map_err(|_| "Analysis task result receiver closed".to_string())
    });
    if let Err(error) = registration {
        settle_registration_failure(&db_path, &job_id, &error)?;
        return Err(registration_error(error));
    }

    event_bridge::emit_job_created(app, request.case_id, &task_id, request.kind);
    let result = result_rx
        .recv()
        .map_err(|_| CommandError::internal("Analysis task ended without a result"))??;
    Ok(result)
}

fn schedule_projection_best_effort<T, F>(case_id: &str, schedule: F)
where
    F: FnOnce() -> Result<T, CommandError>,
{
    if let Err(error) = schedule() {
        tracing::warn!(
            case_id,
            error = %error,
            "Analysis completed, but scheduling the follow-up case projection failed"
        );
    }
}

fn execute_with_outcome<T, F>(
    app: Option<&AppHandle>,
    db_path: &Path,
    case_id: &str,
    job_id: &str,
    kind: &str,
    cancel_token: Arc<AtomicBool>,
    operation: F,
) -> Result<T, CommandError>
where
    T: Send + 'static,
    F: FnOnce(
            &rusqlite::Connection,
            Arc<AtomicBool>,
        ) -> Result<AnalysisTaskOutcome<T>, CommandError>
        + Send
        + 'static,
{
    let connection = source_kernel::connection::open_existing_case_db(db_path)
        .map_err(source_kernel::connection::command_error_from_db)?;
    let job = domain::JobId(job_id.to_string());
    let repo = JobRepo::new(&connection);
    if !repo
        .start(&job)
        .map_err(source_kernel::connection::command_error_from_db)?
    {
        return Err(CommandError::cancelled(
            "Analysis task cancelled before execution",
        ));
    }
    repo.update_progress(&job, 2, "Analysis task admitted")
        .map_err(source_kernel::connection::command_error_from_db)?;
    if let Some(app) = app {
        event_bridge::emit_job_started(app, case_id, job_id, &format!("{kind} started"));
        event_bridge::emit_job_progress(app, case_id, job_id, 2, "Analysis task admitted");
    }

    match operation(&connection, cancel_token) {
        Ok(result) => {
            outcome::settle(&repo, case_id, &job, kind, app, &result)?;
            Ok(result.value)
        }
        Err(error) if error.category == "cancelled" => {
            let detail = error.message.clone();
            repo.cancel(&job, &detail)
                .map_err(source_kernel::connection::command_error_from_db)?;
            if let Some(app) = app {
                event_bridge::emit_job_cancelled(app, case_id, job_id, &detail);
            }
            Err(error)
        }
        Err(error) => {
            let detail = error.message.clone();
            repo.fail(&job, &detail)
                .map_err(source_kernel::connection::command_error_from_db)?;
            if let Some(app) = app {
                event_bridge::emit_job_failed(app, case_id, job_id, &detail);
            }
            Err(error)
        }
    }
}

fn emit_completed(app: Option<&AppHandle>, case_id: &str, job_id: &str, detail: &str) {
    if let Some(app) = app {
        event_bridge::emit_job_progress(app, case_id, job_id, 100, detail);
        event_bridge::emit_job_completed(app, case_id, job_id, detail);
    }
}

fn settle_registration_failure(
    db_path: &Path,
    job_id: &domain::JobId,
    error: &TaskRegistrationError,
) -> Result<(), CommandError> {
    let connection = source_kernel::connection::open_existing_case_db(db_path)
        .map_err(source_kernel::connection::command_error_from_db)?;
    let detail = format!("Analysis task registration failed: {error}");
    JobRepo::new(&connection)
        .fail(job_id, &detail)
        .map_err(source_kernel::connection::command_error_from_db)
}

fn registration_error(error: TaskRegistrationError) -> CommandError {
    match error {
        TaskRegistrationError::DuplicateTaskId(_) => {
            CommandError::conflict("Analysis task is already running")
        }
        TaskRegistrationError::RetiredCase(_) | TaskRegistrationError::RetiredDataSource { .. } => {
            CommandError::conflict("Analysis task targets a retired case or data source")
        }
        other => CommandError::internal(format!("Analysis task registration failed: {other}")),
    }
}

#[cfg(test)]
#[path = "../tests/unit/analysis_task_jobs.rs"]
mod tests;
