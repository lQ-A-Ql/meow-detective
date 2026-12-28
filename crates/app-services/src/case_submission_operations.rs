use crate::tasks::{self, McpTaskError, ReportTaskAdmission, TaskSubmission};
use case_operations::{OperationError, SubmissionError, SubmissionOperations};
use domain::report::ReportFormat;

impl SubmissionOperations for crate::CaseOperations {
    type Plan = tasks::EvidenceTaskPlan;
    fn content(
        &self,
        context: TaskSubmission<'_>,
        source_id: &str,
    ) -> Result<Self::Plan, SubmissionError> {
        tasks::submit_content_index(context, source_id).map_err(submission_error)
    }
    fn report(
        &self,
        context: TaskSubmission<'_>,
        format: ReportFormat,
    ) -> Result<ReportTaskAdmission, SubmissionError> {
        tasks::submit_report_export(context, format).map_err(submission_error)
    }
}

fn submission_error(error: McpTaskError) -> SubmissionError {
    match error {
        McpTaskError::Conflict(message) => SubmissionError::Conflict(message),
        other => SubmissionError::Service(OperationError::new(other)),
    }
}
