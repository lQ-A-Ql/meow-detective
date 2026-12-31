mod query;
mod validation;

use std::collections::BTreeMap;

use domain::structure::{RunKey, RunOwner, RunState, StructureGoalReport, StructureGoalResult};

use super::{RunEvent, RunRepoError, RunRepoResult, StructureRunRepo};

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub(super) fn goal_completion_counts(&self, owner: &RunOwner) -> RunRepoResult<(u64, u64)> {
        let results = self.goal_results(&owner.key, &owner.attempt_id)?;
        let run = self.get(&owner.key)?.ok_or(RunRepoError::NotFound)?;
        let submission: domain::structure::StructureSubmission =
            serde_json::from_value(run.registration.request.payload)?;
        let required = submission
            .goals
            .contains(&domain::structure::StructureGoal::Analyze);
        if required && results.is_empty() {
            return Err(RunRepoError::Invalid("analysis has no named goal results"));
        }
        if !results.is_empty() {
            validation::require_declared(&submission, &results)?;
        }
        let verified = results
            .iter()
            .filter(|result| {
                matches!(
                    result.status,
                    domain::structure::TargetStatus::Verified
                        | domain::structure::TargetStatus::Partial
                ) && !result.evidence_ids.is_empty()
            })
            .count() as u64;
        let incomplete = results
            .iter()
            .filter(|result| result.status != domain::structure::TargetStatus::Verified)
            .count() as u64;
        Ok((verified, incomplete))
    }

    pub fn record_goal_results(
        &self,
        owner: &RunOwner,
        report: &StructureGoalReport,
    ) -> RunRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let transaction = self.write()?;
        self.record_goal_results_in_transaction(owner, report)?;
        transaction.commit()?;
        Ok(())
    }

    pub fn record_goal_results_in_transaction(
        &self,
        owner: &RunOwner,
        report: &StructureGoalReport,
    ) -> RunRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction()?;
        self.require_owner(owner, RunState::Running)?;
        report
            .validate()
            .map_err(|_| RunRepoError::Invalid("goal report"))?;
        let existing = self.goal_results(&owner.key, &owner.attempt_id)?;
        if !existing.is_empty() {
            let expected = indexed(&report.results);
            if indexed(&existing) != expected {
                return Err(RunRepoError::Conflict("goal results"));
            }
            return Ok(());
        }
        validation::validate(self, owner, report)?;
        for result in &report.results {
            let supports = validation::supports(self, owner, result)?;
            self.append_event(
                owner,
                &RunEvent::GoalResultRecorded {
                    consumer_id: result.consumer_id.clone(),
                    goal: result.goal,
                    profile_id: result.profile_id.clone(),
                    status: result.status,
                    error: result.error.clone(),
                },
            )?;
            for support in supports {
                self.append_event(owner, &support)?;
            }
        }
        Ok(())
    }

    pub fn goal_results(
        &self,
        key: &RunKey,
        attempt_id: &str,
    ) -> RunRepoResult<Vec<StructureGoalResult>> {
        query::read(self, key, attempt_id)
    }
}

fn indexed(
    results: &[StructureGoalResult],
) -> BTreeMap<(&str, domain::structure::StructureGoal, Option<&str>), &StructureGoalResult> {
    results
        .iter()
        .map(|result| {
            (
                (
                    result.consumer_id.as_str(),
                    result.goal,
                    result.profile_id.as_deref(),
                ),
                result,
            )
        })
        .collect()
}
