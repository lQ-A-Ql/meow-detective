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
        persistence_sqlite::repositories::StructureRunControlRepo::new(execution.connection)
            .required_input_source_ids(execution.owner)?;
    let mut seeds = BTreeMap::new();
    let (range, namespace) = requested_inputs(request);
    for capture in &request.source_scope {
        if !selected.contains(&capture.source.source_id) {
            continue;
        }
        if submission.import_options.is_some() || super::storage_discovery(submission) {
            let mut entry = native_source_seed(execution.connection, capture, scope)?;
            if let Some(windows) = request
                .version_selection
                .storage()
                .and_then(|selection| selection.windows.get(&capture.source.source_id))
            {
                use domain::structure::{CapabilityRef, TargetCoverage};
                let capability = entry.capability;
                let TargetCoverage::Bytes(mut bytes) = capability.coverage else {
                    return Err(StructureRunServiceError::InvalidRequest);
                };
                bytes.requested.clone_from(windows);
                bytes.unknown.clone_from(windows);
                entry.capability = CapabilityRef::new(
                    capability.target_id,
                    capability.view_id,
                    capability.kind,
                    capability.revision,
                    capability.integrity,
                    TargetCoverage::Bytes(bytes),
                )
                .map_err(|_| StructureRunServiceError::InvalidRequest)?;
            }
            add(&mut seeds, entry)?;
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
    if submission.import_options.is_some() || super::storage_discovery(submission) {
        return Ok(seeds.into_values().collect());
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
