use crate::tasks;
use case_operations::{OperationError, TaskOperations};
use domain::{
    evidence_task::EvidenceTask, job_query::JobSnapshot, report::ReportHistoryItem, CaseId, JobId,
};
use persistence_sqlite::CaseReadView;

impl TaskOperations for crate::CaseOperations {
    fn jobs(&self, db: CaseReadView<'_>) -> Result<Vec<JobSnapshot>, OperationError> {
        tasks::get_jobs_from_db(&db).map_err(OperationError::new)
    }
    fn job(&self, db: CaseReadView<'_>, id: &JobId) -> Result<Option<JobSnapshot>, OperationError> {
        match tasks::get_job_from_db(&db, id) {
            Err(tasks::JobServiceError::NotFound(_)) => Ok(None),
            result => result.map(Some).map_err(OperationError::new),
        }
    }
    fn evidence_task(
        &self,
        db: CaseReadView<'_>,
        case: &CaseId,
        id: &str,
    ) -> Result<Option<EvidenceTask>, OperationError> {
        match tasks::get(&db, case, id) {
            Err(tasks::EvidenceTaskError::NotFound) => Ok(None),
            result => result.map(Some).map_err(OperationError::new),
        }
    }
    fn report_history(
        &self,
        db: CaseReadView<'_>,
        case: &str,
    ) -> Result<Vec<ReportHistoryItem>, OperationError> {
        crate::investigation::get_report_history(&db, case).map_err(OperationError::new)
    }
}
