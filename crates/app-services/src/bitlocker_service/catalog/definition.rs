use std::collections::BTreeSet;

use domain::structure::{
    canonical_identity, canonical_identity_digest, ActivitySubject, CapabilityKind,
    OrderingRequirement, StructureRequest, StructureStage, WorkIdentity,
};
use import_core::catalog::BitLockerCatalogSelection;
use structure_runtime::structure_runtime::ActivityDefinition;
use structure_runtime::structure_runtime::CapabilityEntry;
use structure_runtime::structure_runtime::NativeInputBinding;
use structure_runtime::structure_runtime::RuntimeError;
use structure_runtime::structure_runtime::UnlockedCatalogParameters;
use structure_runtime::structure_runtime::UNLOCKED_CATALOG_ADAPTER;
use structure_runtime::structure_runtime::UNLOCKED_CATALOG_OPERATION;
use structure_runtime::structure_runtime::UNLOCKED_CATALOG_VERSION;

pub(super) fn definition(
    request: &StructureRequest,
    selection: &BitLockerCatalogSelection,
    input: &CapabilityEntry,
) -> Result<ActivityDefinition, RuntimeError> {
    selection
        .validate()
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    let capture = &selection.capture;
    if capture.source.case_id != request.case_id
        || input.capability.revision != capture.source.revision
        || !matches!(
            input.capability.kind,
            CapabilityKind::AcquiredBytes | CapabilityKind::BlockRange
        )
        || input.capability.view_id != canonical_identity("registered-source-view-v1", capture)?
        || !request.adapter_hints.contains(
            &selection
                .request_hint()
                .map_err(|_| RuntimeError::InvalidDefinition)?,
        )
    {
        return Err(RuntimeError::InvalidDefinition);
    }
    match &request.version_selection {
        domain::structure::VersionSelection::Current => {}
        domain::structure::VersionSelection::Exact { view_id }
            if view_id == &input.capability.view_id => {}
        _ => {
            return Err(RuntimeError::Target(
                domain::structure::TargetFailure::UnsupportedFeature {
                    capability: CapabilityKind::Namespace,
                },
            ));
        }
    }
    let subject = ActivitySubject::Source {
        capture: capture.clone(),
    };
    let parameters = UnlockedCatalogParameters {
        selection: selection.clone(),
        input: NativeInputBinding {
            capture: capture.clone(),
            capability: input.capability.clone(),
        },
    };
    let definition = ActivityDefinition {
        work: WorkIdentity {
            operation_id: operation_id(input.capability.kind).into(),
            adapter_id: UNLOCKED_CATALOG_ADAPTER.into(),
            adapter_version: UNLOCKED_CATALOG_VERSION.into(),
            goal_id: canonical_identity("structure-goals-v1", &request.goals)?,
            input_capability_versions: BTreeSet::from([input.capability.id.clone()]),
            selector_sha256: subject
                .selector_digest()
                .map_err(|_| RuntimeError::InvalidDefinition)?,
            version_witness_sha256: canonical_identity_digest(
                "bitlocker-catalog-input-v1",
                &parameters,
            )?,
            scope_witness_sha256: canonical_identity_digest("binding-scope-v1", &input.scope_id)?,
            ordering: OrderingRequirement::Unordered,
            policy_version: UNLOCKED_CATALOG_VERSION.into(),
        },
        stage: StructureStage::TargetPlanning,
        subject,
        scope_id: input.scope_id.clone(),
        required_capabilities: BTreeSet::from([input.capability.kind]),
        requested_coverage: None,
        dependencies: BTreeSet::new(),
        parameters: serde_json::to_value(parameters)
            .map_err(|_| RuntimeError::InvalidDefinition)?,
    };
    definition.validate()?;
    Ok(definition)
}

pub(super) fn operation_id(kind: CapabilityKind) -> &'static str {
    match kind {
        CapabilityKind::AcquiredBytes => UNLOCKED_CATALOG_OPERATION,
        CapabilityKind::BlockRange => "publish-unlocked-block-partition",
        _ => unreachable!("BitLocker source activities accept block content"),
    }
}
