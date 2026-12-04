use std::{
    collections::{BTreeMap, BTreeSet},
    sync::atomic::Ordering,
};

use domain::structure::{
    CancellationScope, CapabilityKind, EvidenceRequirement, TargetCoverage, TargetFailure,
    TargetResult, TargetSelector, TargetStatus, VersionSelection,
};

use super::{frontier::CapabilityIndex, RuntimeError, RuntimeStart};

pub(super) fn complete(
    start: &RuntimeStart<'_>,
    capabilities: &CapabilityIndex,
    results: &mut BTreeMap<String, TargetResult>,
) -> Result<(), RuntimeError> {
    for target in &start.request.targets {
        let target_id = target
            .identity()
            .map_err(|_| RuntimeError::InvalidDefinition)?;
        if results.contains_key(&target_id) {
            continue;
        }
        let required = required_capability(target);
        let (status, failure) = if start.cancel.load(Ordering::Acquire) {
            (
                TargetStatus::Cancelled,
                TargetFailure::Cancelled {
                    scope: CancellationScope::Run,
                },
            )
        } else {
            unresolved_failure(
                target,
                &start.request.version_selection,
                required,
                capabilities,
            )
        };
        let result = TargetResult {
            target_id: target_id.clone(),
            status,
            required_capabilities: BTreeSet::from([required]),
            coverage: TargetCoverage::Unresolved(target.clone()),
            evidence_ids: BTreeSet::new(),
            error: Some(failure),
        };
        result.validate().map_err(|_| RuntimeError::InvalidOutput)?;
        results.insert(target_id, result);
    }
    Ok(())
}

fn unresolved_failure(
    target: &TargetSelector,
    version: &VersionSelection,
    required: CapabilityKind,
    capabilities: &CapabilityIndex,
) -> (TargetStatus, TargetFailure) {
    if matches!(version, VersionSelection::Historical { .. })
        || matches!(version, VersionSelection::Exact { view_id }
            if view_id != target.view_id()
                || !capabilities.entries().any(|entry| &entry.capability.view_id == view_id))
        || missing_namespace_version(target, capabilities)
    {
        return (
            TargetStatus::NeedsEvidence,
            TargetFailure::MissingEvidence {
                requirement: EvidenceRequirement::NativeVersionWitness,
            },
        );
    }
    if capabilities.entries().any(|entry| {
        entry.capability.view_id == target.view_id() && entry.capability.kind == required
    }) {
        return (
            TargetStatus::UnsupportedFeature,
            TargetFailure::UnsupportedFeature {
                capability: required,
            },
        );
    }
    (
        TargetStatus::NeedsEvidence,
        TargetFailure::MissingCapabilities {
            capabilities: BTreeSet::from([required]),
        },
    )
}

fn missing_namespace_version(target: &TargetSelector, capabilities: &CapabilityIndex) -> bool {
    let snapshot = match target {
        TargetSelector::Namespace {
            namespace_snapshot, ..
        }
        | TargetSelector::File {
            namespace_snapshot, ..
        } => namespace_snapshot,
        _ => return false,
    };
    let mut known = false;
    for coverage in capabilities
        .entries()
        .filter(|entry| entry.capability.view_id == target.view_id())
        .filter_map(|entry| match &entry.capability.coverage {
            TargetCoverage::Namespace(coverage) => Some(coverage),
            _ => None,
        })
    {
        known = true;
        if &coverage.context.version.native_value == snapshot {
            return false;
        }
    }
    known
}

pub(super) fn required_capability(target: &TargetSelector) -> CapabilityKind {
    match target {
        TargetSelector::Block { .. } => CapabilityKind::BlockRange,
        TargetSelector::File { .. } => CapabilityKind::FileRange,
        TargetSelector::Object { .. } => CapabilityKind::ObjectRange,
        TargetSelector::Key { .. } => CapabilityKind::KeyRange,
        TargetSelector::Namespace { .. } => CapabilityKind::Namespace,
        TargetSelector::Event { .. } => CapabilityKind::EventRange,
        TargetSelector::Runtime { .. } => CapabilityKind::RuntimeState,
    }
}
