use domain::structure::{SourceCaptureRef, StructureGoal, StructureRequest, TargetSelector};
use persistence_sqlite::CaseReadAccess;

use super::super::{
    analysis_source_seeds, frontier::CapabilityEntry, LayerAnalysisProfile, RuntimeError,
};
use super::validate_analysis_profiles;

/// Reuses published-generation seed identities. Explicit targets retain their native identifiers.
pub fn requested_layer_analysis_seeds(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &std::path::Path,
    request: &StructureRequest,
    captures: &[SourceCaptureRef],
) -> Result<Vec<CapabilityEntry>, RuntimeError> {
    let plan = validate_analysis_profiles(&request.goals, &request.analysis_profiles)?;
    if !request.goals.contains(&StructureGoal::Analyze) || plan.layers.is_empty() {
        return Ok(Vec::new());
    }
    let mut seeds = std::collections::BTreeMap::new();
    for capture in captures {
        if !request.source_scope.contains(capture) {
            return Err(RuntimeError::InvalidDefinition);
        }
        for entry in seeds_for_capture(connection, root, request, capture, &plan.layers, None)? {
            seeds.insert(entry.capability.id.clone(), entry);
        }
    }
    Ok(seeds.into_values().collect())
}

pub(super) fn seeds_for_capture(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &std::path::Path,
    request: &StructureRequest,
    capture: &SourceCaptureRef,
    profiles: &[LayerAnalysisProfile],
    input: Option<&domain::structure::CapabilityRef>,
) -> Result<Vec<CapabilityEntry>, RuntimeError> {
    let scope = super::super::source_scope_id(request)?;
    let mut seeds = std::collections::BTreeMap::new();
    let selected_namespace = request.analysis_profiles.contains("native-import")
        && input.is_some_and(|input| {
            request
                .targets
                .iter()
                .any(|target| super::consumers::namespace_matches(target, input))
        });
    for &profile in profiles {
        let ids = if selected_namespace {
            super::layer_inputs::native_ids(connection, root, capture, profile)?
        } else {
            native_ids(connection, root, request, capture, profile)?
        };
        for id in ids {
            let entries = analysis_source_seeds(connection, root, capture, &scope, profile, &id)?;
            if !request.targets.is_empty()
                && !selected_namespace
                && !entries.iter().any(|entry| {
                    request.targets.iter().any(|target| {
                        target.view_id() == entry.capability.view_id
                            && target
                                .identity()
                                .is_ok_and(|id| id == entry.capability.target_id)
                    })
                })
            {
                continue;
            }
            for entry in entries {
                seeds.insert(entry.capability.id.clone(), entry);
            }
        }
    }
    Ok(seeds.into_values().collect())
}

fn native_ids(
    connection: &(impl CaseReadAccess + ?Sized),
    root: &std::path::Path,
    request: &StructureRequest,
    capture: &SourceCaptureRef,
    profile: LayerAnalysisProfile,
) -> Result<std::collections::BTreeSet<String>, RuntimeError> {
    let actual = super::layer_inputs::native_ids(connection, root, capture, profile)?;
    if actual.is_empty() {
        return Ok(actual);
    }
    if request.targets.is_empty() {
        return Ok(actual);
    }
    Ok(request
        .targets
        .iter()
        .filter_map(|target| match target {
            TargetSelector::Namespace { root_id, .. }
                if profile != LayerAnalysisProfile::CephFsNamespace || actual.contains(root_id) =>
            {
                Some(root_id.clone())
            }
            _ => None,
        })
        .collect())
}
