use crate::state::{AppState, TaskScope};
use domain::report::ExportReportRequest;
use std::{
    path::Path,
    sync::{atomic::AtomicBool, Arc},
};
use transport::CommandError;

pub(crate) fn start_existing(
    state: &AppState,
    case: &domain::CaseMeta,
    root: &Path,
    request: ExportReportRequest,
    task_id: String,
    connection: &mut app_services::cases::CaseWriteSession,
) -> Result<(), CommandError> {
    if state.task_manager().is_running(&task_id) {
        return Ok(());
    }
    let case_id = case.id.0.clone();

    let job = domain::JobId(task_id);
    let case = case.clone();
    let root = root.to_owned();
    let token = Arc::new(AtomicBool::new(false));
    let worker_token = token.clone();
    let worker_id = job.clone();
    let mut worker_connection =
        match app_services::cases::open_existing_case_db(&root.join("app.db")) {
            Ok(session) => session,
            Err(error) => {
                app_services::tasks::fail_pending_dispatch(
                    connection,
                    &case.id,
                    &job,
                    "REPORT_DISPATCH_FAILED",
                )
                .map_err(CommandError::from_typed_service_error)?;
                return Err(CommandError::from_typed_service_error(error));
            }
        };
    let registration = state.task_manager().spawn_scoped(
        job.0.clone(),
        TaskScope::case(case_id, job.0.clone()),
        token,
        move || {
            let connection = &mut worker_connection;
            if !app_services::tasks::start_bound_job(connection, &worker_id)
                .map_err(|error| error.to_string())?
            {
                return Ok(());
            }
            let result = app_services::investigation::export_report_for_job(
                app_services::investigation::ReportExportContext {
                    connection,
                    case: &case,
                    case_root: &root,
                    request: &request,
                    cancel: &worker_token,
                },
                &worker_id,
            );
            match result {
                Ok(_) => Ok(()),
                Err(error) => {
                    let error = CommandError::from_typed_service_error(error);
                    app_services::tasks::settle_job_error(
                        &*connection,
                        &worker_id,
                        error.category == "cancelled",
                        &error.message,
                    )
                    .map_err(|error| error.to_string())?;
                    Err(error.to_string())
                }
            }
        },
    );
    match registration {
        Ok(()) | Err(app_services::tasks::TaskRegistrationError::DuplicateTaskId(_)) => Ok(()),
        Err(error) => {
            app_services::tasks::settle_job_error(
                &*connection,
                &job,
                false,
                "Report task registration failed",
            )
            .map_err(CommandError::from_typed_service_error)?;
            Err(CommandError::internal(format!(
                "Report task registration failed: {error}"
            )))
        }
    }
}
