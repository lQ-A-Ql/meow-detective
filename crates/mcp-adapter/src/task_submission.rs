pub use case_operations::{ReportTaskAdmission, TaskSubmission};
use case_operations::{SubmissionError, SubmissionOperations};
use domain::report::ReportFormat;
use transport::CommandError;

pub fn content<S: SubmissionOperations>(
    operations: &S,
    context: TaskSubmission<'_>,
    source_id: &str,
) -> Result<S::Plan, CommandError> {
    operations.content(context, source_id).map_err(map_error)
}

pub fn report(
    operations: &impl SubmissionOperations,
    context: TaskSubmission<'_>,
    format: ReportFormat,
) -> Result<ReportTaskAdmission, CommandError> {
    operations.report(context, format).map_err(map_error)
}

fn map_error(error: SubmissionError) -> CommandError {
    match error {
        SubmissionError::Conflict(message) => CommandError::conflict(message),
        SubmissionError::Service(other) => CommandError::from_typed_service_error(other),
    }
}
