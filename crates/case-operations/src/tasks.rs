use crate::OperationError;
use domain::{
    evidence_task::EvidenceTask,
    job_query::JobSnapshot,
    report::{ExportReportRequest, ReportFormat, ReportHistoryItem},
    CaseId, JobId,
};
use persistence_sqlite::{CaseReadView, CaseWriteSession};
use std::path::Path;

pub struct TaskSubmission<'a> {
    pub connection: &'a mut CaseWriteSession,
    pub root: &'a Path,
    pub case_id: &'a CaseId,
    pub session_id: &'a str,
    pub principal_id: &'a str,
    pub idempotency_key: Option<&'a str>,
}

pub struct ReportTaskAdmission {
    pub job_id: JobId,
    pub request: ExportReportRequest,
    pub created: bool,
    pub launch: bool,
}

pub trait TaskOperations {
    fn jobs(&self, db: CaseReadView<'_>) -> Result<Vec<JobSnapshot>, OperationError>;
    fn job(&self, db: CaseReadView<'_>, id: &JobId) -> Result<Option<JobSnapshot>, OperationError>;
    fn evidence_task(
        &self,
        db: CaseReadView<'_>,
        case: &CaseId,
        id: &str,
    ) -> Result<Option<EvidenceTask>, OperationError>;
    fn report_history(
        &self,
        db: CaseReadView<'_>,
        case: &str,
    ) -> Result<Vec<ReportHistoryItem>, OperationError>;
}

#[derive(Debug, thiserror::Error)]
pub enum SubmissionError {
    #[error("{0}")]
    Conflict(&'static str),
    #[error(transparent)]
    Service(#[from] OperationError),
}

pub trait SubmissionOperations {
    type Plan;
    fn content(
        &self,
        context: TaskSubmission<'_>,
        source_id: &str,
    ) -> Result<Self::Plan, SubmissionError>;
    fn report(
        &self,
        context: TaskSubmission<'_>,
        format: ReportFormat,
    ) -> Result<ReportTaskAdmission, SubmissionError>;
}
