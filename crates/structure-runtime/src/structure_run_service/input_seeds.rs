use std::collections::BTreeMap;

use crate::structure_runtime::{
    frontier::CapabilityEntry, goal_requirements::requested_layer_analysis_seeds,
    native_catalog::published_source_seed, native_discovery::native_source_seed,
    registered_source_seed,
};
use domain::structure::{StructureGoal, StructureRequest, StructureSubmission, TargetSelector};

use super::{StructureRunExecution, StructureRunServiceError};

pub(super) fn prepare(
    execution: &StructureRunExecution<'_>,
    request: &StructureRequest,
    submission: &StructureSubmission,
    scope: &str,
) -> Result<Vec<CapabilityEntry>, StructureRunServiceError> {
    let selected =
        persistence_sqlite::repositories::structure_run_control_repo::StructureRunControlRepo::new(
            execution.connection,
        )
        .required_input_source_ids(execution.owner)
        .map_err(crate::structure_runtime::target_control::TargetControlError::from)
        .map_err(crate::structure_runtime::RuntimeError::from)?;
    let mut seeds = BTreeMap::new();
    let (range, namespace) = requested_inputs(request);
    for capture in &request.source_scope {
        if !selected.contains(&capture.source.source_id) {
            continue;
        }
        if submission.import_options.is_some() {
            add(
                &mut seeds,
                native_source_seed(execution.connection, capture, scope)?,
            )?;
            continue;
        }
        if range {
            add(
                &mut seeds,
                registered_source_seed(execution.connection, capture, scope)?,
            )?;
        }
        if namespace {
            add(
                &mut seeds,
                published_source_seed(execution.connection, capture, scope)?,
            )?;
        }
    }
    let captures = request
        .source_scope
        .iter()
        .filter(|capture| selected.contains(&capture.source.source_id))
        .cloned()
        .collect::<Vec<_>>();
    for seed in requested_layer_analysis_seeds(
        execution.connection,
        execution.case_root,
        request,
        &captures,
    )? {
        add(&mut seeds, seed)?;
    }
    Ok(seeds.into_values().collect())
}

fn requested_inputs(request: &StructureRequest) -> (bool, bool) {
    let range = request.goals.iter().any(|goal| {
        matches!(
            goal,
            StructureGoal::RangeRead | StructureGoal::DeepVerify | StructureGoal::Inventory
        )
    }) || request
        .targets
        .iter()
        .any(|target| matches!(target, TargetSelector::Block { .. }));
    let namespace = request.targets.iter().any(|target| {
        matches!(
            target,
            TargetSelector::Namespace { .. } | TargetSelector::File { .. }
        )
    }) || request.goals.contains(&StructureGoal::NamespaceQuery)
        || request.goals.contains(&StructureGoal::Analyze);
    (range, namespace)
}

fn add(
    seeds: &mut BTreeMap<String, CapabilityEntry>,
    entry: CapabilityEntry,
) -> Result<(), StructureRunServiceError> {
    if let Some(existing) = seeds.get_mut(&entry.capability.id) {
        if existing.capability != entry.capability || existing.scope_id != entry.scope_id {
            return Err(StructureRunServiceError::InvalidRequest);
        }
        existing.native_roles.extend(entry.native_roles);
    } else {
        seeds.insert(entry.capability.id.clone(), entry);
    }
    Ok(())
}
