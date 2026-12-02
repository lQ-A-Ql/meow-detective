use std::collections::{BTreeMap, BTreeSet, VecDeque};

use domain::structure::{ActivityState, TargetFailure, TargetStatus};

use super::{report::ReportContext, RuntimeError};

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
