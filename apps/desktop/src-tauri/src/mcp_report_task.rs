use crate::{
    job_admission::{Admission, Kind, Origin},
    state::{AppState, TaskScope},
};
use domain::report::ExportReportRequest;
use std::path::Path;
use transport::CommandError;

pub(crate) fn start_existing(
    state: &AppState,
    case: &domain::CaseMeta,
    root: &Path,
    request: ExportReportRequest,
    task_id: String,
    connection: &mut app_services::cases::CaseWriteSession,
    origin: Origin,
) -> Result<(), CommandError> {
    if state.task_manager().is_running(&task_id) {
        return Ok(());
    }
    let scope = TaskScope::case(case.id.0.clone(), task_id.clone());
    let admission = Admission {
        case: case.id.clone(),
        job: domain::JobId(task_id),
        kind: Kind::Report,
        events: None,
        origin,
    };
    let case = case.clone();
    let root = root.to_owned();
    let worker_id = admission.job.clone();
    let session = crate::job_admission::open(&root.join("app.db"))
        .map_err(|error| admission.reject(connection, error))?;
    admission
        .spawn(
            state.task_manager(),
            scope,
            session,
            move |mut connection, worker_token| {
                let result = app_services::investigation::export_report_for_job(
                    app_services::investigation::ReportExportContext {
                        connection: &mut connection,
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
                            &connection,
                            &worker_id,
                            error.category == "cancelled",
                            &error.message,
                        )
                        .map_err(|error| error.to_string())?;
                        Err(error.to_string())
                    }
                }
            },
        )
        .map_err(|error| admission.reject(connection, error))
}
