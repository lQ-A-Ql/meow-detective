use super::structure_runtime;
use domain::structure::{StructureGoalReport, TargetStatus};
use structure_runtime::structure_runtime::{RuntimeError, RuntimeReport};

pub trait RuntimeReportTestExt {
    fn goal_completion_metadata(&self) -> Result<StructureGoalReport, RuntimeError>;
    fn goals_complete(&self) -> bool;
    fn has_verified_goals(&self) -> bool;
}

impl RuntimeReportTestExt for RuntimeReport {
    fn goal_completion_metadata(&self) -> Result<StructureGoalReport, RuntimeError> {
        StructureGoalReport::new(self.goal_results.clone()).map_err(|_| RuntimeError::InvalidOutput)
    }

    fn goals_complete(&self) -> bool {
        !self.goal_results.is_empty()
            && self
                .goal_results
                .iter()
                .all(|result| result.status == TargetStatus::Verified)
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
