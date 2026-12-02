use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{ActivityState, RunState, TargetResult, TargetStatus};
use persistence_sqlite::repositories::structure_run_control_repo::RunControlScope;

use super::{
    super::ActivityDag,
    demand::{closure, dependencies, terminal_roots},
    TargetConsumers, TargetControlError, TargetControlResult,
};

pub struct RetryState<'a> {
    pub attempt_state: RunState,
    pub targets: &'a BTreeMap<String, TargetResult>,
    pub activities: &'a BTreeMap<String, ActivityState>,
    pub unavailable_work: &'a BTreeSet<String>,
    /// Actual processingComplete=false outputs retain valid proofs but still need retry work.
    pub incomplete_work: &'a BTreeSet<String>,
    /// Successful outputs already validated by the existing stored_output/proof path.
    pub reusable_work: &'a BTreeSet<String>,
    pub goal_results: &'a [domain::structure::StructureGoalResult],
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct RetryPlan {
    pub targets: BTreeSet<String>,
    pub execute_work: BTreeSet<String>,
    pub reuse_work: BTreeSet<String>,
    pub unresolved_targets: BTreeSet<String>,
}

pub fn plan_retry(
    dag: &ActivityDag,
    consumers: &TargetConsumers,
    scope: &RunControlScope,
    prior: RetryState<'_>,
) -> TargetControlResult<RetryPlan> {
    if !prior.attempt_state.allows_retry() {
        return Err(TargetControlError::InvalidRequest);
    }
    let selected = consumers.resolve(Some(scope))?;
    let mut plan = RetryPlan::default();
    for target in selected {
        if !retryable(dag, consumers, &target, &prior)? {
            if matches!(scope, RunControlScope::Targets { target_ids } if target_ids.contains(&target))
            {
                return Err(TargetControlError::NotRetryable(target));
            }
            continue;
        }
        let roots = consumers.target_roots(&target)?;
        let roots = if prior
            .targets
            .get(&target)
            .is_some_and(|result| result.status == TargetStatus::Partial)
        {
            roots
        } else {
            terminal_roots(dag, consumers, roots)?
        };
        if roots.is_empty() {
            plan.unresolved_targets.insert(target.clone());
        }
        let force = prior
            .targets
            .get(&target)
            .is_some_and(|result| result.status != TargetStatus::Verified);
        for root in roots {
            select_work(dag, consumers, &root, force, &prior, &mut plan)?;
        }
        plan.targets.insert(target);
    }
    if plan.targets.is_empty() {
        return Err(TargetControlError::EmptyRetry);
    }
    plan.reuse_work = plan
        .reuse_work
        .difference(&plan.execute_work)
        .cloned()
        .collect();
    Ok(plan)
}

impl RetryPlan {
    pub fn demand(
        &self,
        request: &domain::structure::StructureRequest,
        dag: &ActivityDag,
        consumers: &TargetConsumers,
        cancelled_targets: BTreeSet<String>,
    ) -> TargetControlResult<super::DemandPlan> {
        let active = self
            .targets
            .difference(&cancelled_targets)
            .cloned()
            .collect();
        super::DemandPlan::build(request, dag, consumers, active, cancelled_targets)
    }
}

fn retryable(
    dag: &ActivityDag,
    consumers: &TargetConsumers,
    target: &str,
    prior: &RetryState<'_>,
) -> TargetControlResult<bool> {
    if prior.goal_results.iter().any(|result| {
        (result.consumer_id == target
            || (result.consumer_id == consumers.request_id && consumers.requested.contains(target)))
            && result.status != TargetStatus::Verified
    }) {
        return Ok(true);
    }
    if prior
        .targets
        .get(target)
        .is_some_and(|result| result.status != TargetStatus::Verified)
    {
        return Ok(true);
    }
    let mut executed = false;
    for key in closure(dag, consumers, consumers.target_roots(target)?)? {
        executed |= prior.activities.contains_key(&key);
        if prior.unavailable_work.contains(&key)
            || prior.incomplete_work.contains(&key)
            || prior.activities.get(&key).is_some_and(|state| {
                matches!(
                    state,
                    ActivityState::Failed | ActivityState::Blocked | ActivityState::Cancelled
                )
            })
        {
            return Ok(true);
        }
    }
    Ok(!executed
        && !prior.targets.contains_key(target)
        && consumers.requested.contains(target)
        && matches!(
            prior.attempt_state,
            RunState::Cancelled | RunState::Interrupted
        ))
}

fn select_work(
    dag: &ActivityDag,
    consumers: &TargetConsumers,
    root: &str,
    force_root: bool,
    prior: &RetryState<'_>,
    plan: &mut RetryPlan,
) -> TargetControlResult<()> {
    let mut pending = vec![(root.to_owned(), force_root)];
    let mut visited = BTreeSet::new();
    while let Some((key, force)) = pending.pop() {
        if !visited.insert(key.clone()) {
            continue;
        }
        if !force
            && !prior.unavailable_work.contains(&key)
            && !prior.incomplete_work.contains(&key)
            && prior.activities.get(&key) == Some(&ActivityState::Succeeded)
            && prior.reusable_work.contains(&key)
        {
            let inputs = closure(dag, consumers, dependencies(dag, consumers, &key)?)?;
            if inputs.is_disjoint(prior.unavailable_work)
                && inputs.is_disjoint(prior.incomplete_work)
            {
                plan.reuse_work.insert(key);
                continue;
            }
        }
        plan.execute_work.insert(key.clone());
        pending.extend(
            dependencies(dag, consumers, &key)?
                .into_iter()
                .map(|input| (input, false)),
        );
    }
    Ok(())
}
