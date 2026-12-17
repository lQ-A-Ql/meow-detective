//! Typed investigation-step queries scoped to an opaque case read capability.

use crate::{
    repositories::investigation_step_repo::InvestigationStepRepo, CaseReadAccess, DbResult,
};
use domain::investigation_steps::{InvestigationStep, StepFilters};

pub fn list_steps(
    session: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
    filters: &StepFilters,
) -> DbResult<Vec<InvestigationStep>> {
    InvestigationStepRepo::new(session).list_steps(case_id, filters)
}
