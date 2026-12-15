//! Typed investigation-step queries scoped to an opaque case read capability.

use crate::{
    repositories::notebook_repo::NotebookRepo, session::read_conn, CaseReadAccess, DbResult,
};
use domain::notebook::{InvestigationStep, StepFilters};

pub fn steps_revision(session: &(impl CaseReadAccess + ?Sized), case_id: &str) -> DbResult<u64> {
    NotebookRepo::new(read_conn(session)).steps_revision(case_id)
}

pub fn list_steps(
    session: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
    filters: &StepFilters,
) -> DbResult<Vec<InvestigationStep>> {
    NotebookRepo::new(read_conn(session)).list_steps(case_id, filters)
}
