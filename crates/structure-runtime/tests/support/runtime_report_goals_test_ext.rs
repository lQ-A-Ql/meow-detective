use crate::structure_runtime::{RuntimeError, RuntimeReport};
use domain::structure::{StructureGoalReport, TargetStatus};

pub trait RuntimeReportGoalsTestExt {
    fn goal_completion_metadata(&self) -> Result<StructureGoalReport, RuntimeError>;
    fn has_verified_goals(&self) -> bool;
}

impl RuntimeReportGoalsTestExt for RuntimeReport {
    fn goal_completion_metadata(&self) -> Result<StructureGoalReport, RuntimeError> {
        StructureGoalReport::new(self.goal_results.clone()).map_err(|_| RuntimeError::InvalidOutput)
    }

    fn has_verified_goals(&self) -> bool {
        self.goal_results.iter().any(|result| {
            matches!(
                result.status,
                TargetStatus::Verified | TargetStatus::Partial
            ) && !result.evidence_ids.is_empty()
        })
    }
}
