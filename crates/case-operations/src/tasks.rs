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
    connection: &'a mut CaseWriteSession,
    root: &'a Path,
    case_id: &'a CaseId,
    session_id: &'a str,
    principal_id: &'a str,
    idempotency_key: Option<&'a str>,
}

impl<'a> TaskSubmission<'a> {
    pub fn new(
        connection: &'a mut CaseWriteSession,
        root: &'a Path,
        case_id: &'a CaseId,
        session_id: &'a str,
        principal_id: &'a str,
        idempotency_key: Option<&'a str>,
    ) -> Result<Self, crate::CaseBindingError> {
        crate::verify_case_binding(connection, root, case_id)?;
        Ok(Self {
            connection,
            root,
            case_id,
            session_id,
            principal_id,
            idempotency_key,
        })
    }

    pub fn root(&self) -> &'a Path {
        self.root
    }
    pub fn case_id(&self) -> &'a CaseId {
        self.case_id
    }
    pub fn session_id(&self) -> &'a str {
        self.session_id
    }
    pub fn principal_id(&self) -> &'a str {
        self.principal_id
    }
    pub fn idempotency_key(&self) -> Option<&'a str> {
        self.idempotency_key
    }
    pub fn into_connection(self) -> &'a mut CaseWriteSession {
        self.connection
    }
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
