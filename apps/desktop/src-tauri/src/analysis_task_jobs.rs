use std::{
    path::Path,
    sync::{atomic::AtomicBool, mpsc, Arc},
};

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

pub(crate) fn run_task_with_outcome<T, F>(
    state: &AppState,
    app: &AppHandle,
    request: AnalysisTaskRequest<'_>,
    operation: F,
) -> Result<T, CommandError>
where
    T: Send + 'static,
    F: FnOnce(
            &mut app_services::cases::CaseWriteSession,
            Arc<AtomicBool>,
            &domain::JobId,
        ) -> Result<AnalysisTaskOutcome<T>, CommandError>
        + Send
        + 'static,
{
    let db_path = request.case_root.join("app.db");
    let mut connection = app_services::cases::open_existing_case_db(&db_path)
        .map_err(CommandError::from_typed_service_error)?;
    let job_id =
        app_services::tasks::queue_analysis_job(&mut connection, request.case_id, request.kind)
            .map_err(CommandError::from_typed_service_error)?;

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

    let worker_job_id = task_id.clone();
    let worker_case_id = request.case_id.to_owned();
    let manager = state.task_manager().clone();
    let registration = manager.spawn_scoped(task_id.clone(), scope, token, move || {
        event_bridge::emit_job_created(&worker_app, &worker_case_id, &worker_job_id, &worker_kind);
        let id = domain::JobId(worker_job_id.clone());
        let result = execute_with_outcome(
            Some(&worker_app),
            connection,
            &worker_case_id,
            &worker_job_id,
            &worker_kind,
            worker_token,
            move |db, cancel| operation(db, cancel, &id),
        );
        result_tx
            .send(result)
            .map_err(|_| "Analysis task result receiver closed".to_string())
    });
    if let Err(error) = registration {
        settle_registration_failure(&db_path, &job_id, &error)?;
        return Err(registration_error(error));
    }

    let result = result_rx
        .recv()
        .map_err(|_| CommandError::internal("Analysis task ended without a result"))??;
    Ok(result)
}

fn execute_with_outcome<T, F>(
    app: Option<&AppHandle>,
    mut connection: app_services::cases::CaseWriteSession,
    case_id: &str,
    job_id: &str,
    kind: &str,
    cancel_token: Arc<AtomicBool>,
    operation: F,
) -> Result<T, CommandError>
where
    T: Send + 'static,
    F: FnOnce(
            &mut app_services::cases::CaseWriteSession,
            Arc<AtomicBool>,
        ) -> Result<AnalysisTaskOutcome<T>, CommandError>
        + Send
        + 'static,
{
    let job = domain::JobId(job_id.to_string());
    if !app_services::tasks::admit_analysis_job(&mut connection, &job)
        .map_err(CommandError::from_typed_service_error)?
    {
        if let Some(app) = app {
            let snapshot = app_services::tasks::get_job_from_db(&connection, &job)
                .map_err(CommandError::from_typed_service_error)?;
            if snapshot.status == domain::job_query::JobStatus::Cancelled {
                event_bridge::emit_job_cancelled(
                    app,
                    case_id,
                    job_id,
                    "Cancelled before execution",
                );
            }
        }
        return Err(CommandError::cancelled(
            "Analysis task cancelled before execution",
        ));
    }
    if let Some(app) = app {
        event_bridge::emit_job_started(app, case_id, job_id, &format!("{kind} started"));
        event_bridge::emit_job_progress(app, case_id, job_id, 2, "Analysis task admitted");
    }

    let result = operation(&mut connection, cancel_token);
    match result {
        Ok(result) => {
            outcome::settle(&mut connection, case_id, &job, kind, app, &result)?;
            Ok(result.value)
        }
        Err(error) if error.category == "cancelled" => {
            let detail = error.message.clone();
            app_services::tasks::settle_job_error(&connection, &job, true, &detail)
                .map_err(CommandError::from_typed_service_error)?;
            if let Some(app) = app {
                event_bridge::emit_job_cancelled(app, case_id, job_id, &detail);
            }
            Err(error)
        }
        Err(error) => {
            let detail = error.message.clone();
            app_services::tasks::settle_job_error(&connection, &job, false, &detail)
                .map_err(CommandError::from_typed_service_error)?;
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
    let connection = app_services::cases::open_existing_case_db(db_path)
        .map_err(CommandError::from_typed_service_error)?;
    let detail = format!("Analysis task registration failed: {error}");
    app_services::tasks::settle_job_error(&connection, job_id, false, &detail)
        .map_err(CommandError::from_typed_service_error)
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
