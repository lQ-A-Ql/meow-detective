use crate::state::{AppState, TaskScope};
use domain::report::ExportReportRequest;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::McpTaskBindingRepo;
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
) -> Result<(), CommandError> {
    if state.task_manager().is_running(&task_id) {
        return Ok(());
    }
    let case_id = case.id.0.clone();
    let connection = source_kernel::source_db::open_existing_case_db(&root.join("app.db"))
        .map_err(CommandError::from_typed_service_error)?;
    let job = domain::JobId(task_id);
    let case = case.clone();
    let root = root.to_owned();
    let token = Arc::new(AtomicBool::new(false));
    let worker_token = token.clone();
    let worker_id = job.clone();
    let registration = state.task_manager().spawn_scoped(
        job.0.clone(),
        TaskScope::case(case_id, job.0.clone()),
        token,
        move || {
            let mut connection =
                source_kernel::source_db::open_existing_case_db(&root.join("app.db"))
                    .map_err(|error| error.to_string())?;
            if !McpTaskBindingRepo::new(&connection)
                .start_job(&worker_id)
                .map_err(|error| error.to_string())?
            {
                return Ok(());
            }
            let result = app_services::investigation::export_report_for_case(
                app_services::investigation::ReportExportContext {
                    connection: &mut connection,
                    case: &case,
                    case_root: &root,
                    request: &request,
                    cancel: &worker_token,
                },
            );
            let repository = JobRepo::new(&connection);
            match result {
                Ok(report) => repository
                    .complete_committed(&worker_id, &report.file_name)
                    .map_err(|error| error.to_string()),
                Err(error) => {
                    let error = CommandError::from_typed_service_error(error);
                    if error.category == "cancelled" {
                        repository.cancel(&worker_id, &error.message).map(|_| ())
                    } else {
                        repository.fail(&worker_id, &error.message)
                    }
                    .map_err(|error| error.to_string())?;
                    Err(error.to_string())
                }
            }
        },
    );
    match registration {
        Ok(()) | Err(source_kernel::task_runtime::TaskRegistrationError::DuplicateTaskId(_)) => {
            Ok(())
        }
        Err(error) => {
            JobRepo::new(&connection)
                .fail(&job, "Report task registration failed")
                .map_err(CommandError::from_typed_service_error)?;
            Err(CommandError::internal(format!(
                "Report task registration failed: {error}"
            )))
        }
    }
}
