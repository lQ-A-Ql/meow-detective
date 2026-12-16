use std::collections::{BTreeMap, BTreeSet, VecDeque};

use domain::structure::{ActivityState, StructureGoalFailure, TargetFailure, TargetStatus};
use persistence_sqlite::repositories::structure_activity_repo::StructureActivityRepo;

use super::{report::ReportContext, ActivityDag, RuntimeError, RuntimeReport, RuntimeStart};

pub(super) fn refresh_archived(
    start: &RuntimeStart<'_>,
    report: &mut RuntimeReport,
) -> Result<(), RuntimeError> {
    let mut consumers = BTreeMap::<String, Vec<usize>>::new();
    for (index, goal) in report.goal_results.iter().enumerate() {
        for key in &goal.work_keys {
            consumers.entry(key.clone()).or_default().push(index);
        }
    }
    let activities = StructureActivityRepo::new(&*start.connection);
    for (key, failure) in &report.unavailable_activities {
        let Some(indices) = consumers.get(key) else {
            continue;
        };
        let receipt = activities
            .get(&start.request.case_id, &report.run_id, key)?
            .ok_or(RuntimeError::InvalidOutput)?
            .output_receipt
            .ok_or(RuntimeError::InvalidOutput)?;
        for index in indices {
            let goal = &mut report.goal_results[*index];
            goal.evidence_ids.remove(&receipt);
            if goal.error.is_none() {
                goal.error = Some(StructureGoalFailure::Target {
                    failure: failure.clone(),
                });
            }
            if goal.status != TargetStatus::Cancelled {
                goal.status = if goal.evidence_ids.is_empty() {
                    super::goal_requirements::failure_status(failure)
                } else {
                    TargetStatus::Partial
                };
            }
        }
    }
    Ok(())
}

pub(super) fn apply_recorded<'a>(
    dag: &ActivityDag,
    unavailable: impl IntoIterator<Item = (&'a String, &'a TargetFailure)>,
    report: &mut RuntimeReport,
) -> Result<(), RuntimeError> {
    for (key, failure) in unavailable {
        if let Some(result) = dag
            .get(key)
            .ok_or(RuntimeError::InvalidDefinition)?
            .failure_result(failure.clone())?
        {
            match report
                .target_results
                .iter_mut()
                .find(|prior| prior.target_id == result.target_id)
            {
                Some(prior)
                    if *failure == TargetFailure::RequiredDependencyFailed
                        && prior.error.is_some() => {}
                Some(prior) => *prior = result,
                None => report.target_results.push(result),
            }
        }
        report
            .unavailable_activities
            .insert(key.clone(), failure.clone());
    }
    Ok(())
}

pub(super) fn refresh(
    context: &mut ReportContext<'_>,
    unavailable: &mut BTreeMap<String, TargetFailure>,
) -> Result<(), RuntimeError> {
    let consumers = consumers(context);
    let mut checked = BTreeMap::<String, Option<TargetFailure>>::new();
    let mut pending = VecDeque::new();
    for (key, _) in context.dag.definitions() {
        if context.states.get(key) != Some(&ActivityState::Succeeded) {
            continue;
        }
        let Some(proof) = context.proofs.get(key) else {
            continue;
        };
        let failure = match checked.entry(proof.id().into()) {
            std::collections::btree_map::Entry::Occupied(entry) => entry.into_mut(),
            std::collections::btree_map::Entry::Vacant(entry) => {
                let failure = match proof.validate() {
                    Ok(()) => None,
                    Err(error) => Some(
                        super::proof_state::proof_failure(&error).ok_or(RuntimeError::Io(error))?,
                    ),
                };
                entry.insert(failure)
            }
        };
        if let Some(failure) = failure {
            pending.push_back((key.clone(), failure.clone()));
        }
    }
    while let Some((key, failure)) = pending.pop_front() {
        if context.states.get(&key) != Some(&ActivityState::Succeeded)
            || unavailable.contains_key(&key)
        {
            continue;
        }
        unavailable.insert(key.clone(), failure.clone());
        let definition = context
            .dag
            .get(&key)
            .ok_or(RuntimeError::InvalidDefinition)?;
        if let Some(result) = definition.failure_result(failure)? {
            if context.results.get(&result.target_id).is_none_or(|prior| {
                matches!(prior.status, TargetStatus::Verified | TargetStatus::Partial)
            }) {
                context.results.insert(result.target_id.clone(), result);
            }
        }
        if let Some(dependents) = consumers.get(&key) {
            pending.extend(
                dependents
                    .iter()
                    .map(|key| (key.clone(), TargetFailure::RequiredDependencyFailed)),
            );
        }
    }
    Ok(())
}

fn consumers(context: &ReportContext<'_>) -> BTreeMap<String, BTreeSet<String>> {
    let mut producers = BTreeMap::<&str, BTreeSet<&str>>::new();
    for (key, _) in context.dag.definitions() {
        if let Some(proof) = context.proofs.get(key) {
            producers.entry(proof.id()).or_default().insert(key);
        }
    }
    let mut consumers = BTreeMap::<String, BTreeSet<String>>::new();
    for (key, definition) in context.dag.definitions() {
        let input_producers = definition
            .work
            .input_capability_versions
            .iter()
            .filter_map(|id| context.proofs.get(id))
            .filter_map(|proof| producers.get(proof.id()))
            .flatten()
            .copied();
        for parent in definition
            .dependencies
            .iter()
            .map(String::as_str)
            .chain(input_producers)
        {
            if parent != key.as_str() {
                consumers
                    .entry(parent.into())
                    .or_default()
                    .insert(key.clone());
            }
        }
    }
    consumers
}
