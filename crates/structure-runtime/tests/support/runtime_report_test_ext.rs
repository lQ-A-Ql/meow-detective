use super::runtime_api::structure_runtime::RuntimeReport;
use domain::structure::TargetStatus;

pub trait RuntimeReportTestExt {
    fn goals_complete(&self) -> bool;
}

impl RuntimeReportTestExt for RuntimeReport {
    fn goals_complete(&self) -> bool {
        !self.goal_results.is_empty()
            && self
                .goal_results
                .iter()
                .all(|result| result.status == TargetStatus::Verified)
    }
}
