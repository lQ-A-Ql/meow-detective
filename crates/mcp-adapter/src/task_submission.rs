use app_services::tasks::submit_content_index;
use app_services::tasks::submit_report_export;
use app_services::tasks::EvidenceTaskPlan;
use app_services::tasks::McpTaskError;
pub use app_services::tasks::ReportTaskAdmission;
pub use app_services::tasks::TaskSubmission;
use domain::report::ReportFormat;
use transport::CommandError;

pub fn content(
    context: TaskSubmission<'_>,
    source_id: &str,
) -> Result<EvidenceTaskPlan, CommandError> {
    submit_content_index(context, source_id).map_err(map_error)
}

pub fn report(
    context: TaskSubmission<'_>,
    format: ReportFormat,
) -> Result<ReportTaskAdmission, CommandError> {
    submit_report_export(context, format).map_err(map_error)
}

fn map_error(error: McpTaskError) -> CommandError {
    match error {
        McpTaskError::Conflict(message) => CommandError::conflict(message),
        other => CommandError::from_typed_service_error(other),
    }
}
