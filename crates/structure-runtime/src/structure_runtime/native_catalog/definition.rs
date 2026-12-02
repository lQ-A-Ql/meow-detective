use std::collections::BTreeSet;

use domain::structure::{
    canonical_identity, canonical_identity_digest, ActivitySubject, CapabilityKind,
    OrderingRequirement, SourceCaptureRef, StructureRequest, StructureStage, WorkIdentity,
};
use serde::{Deserialize, Serialize};

use super::super::{
    frontier::CapabilityEntry,
    native_discovery::{NativeInputBinding, BLUESTORE_CANDIDATE_ROLE},
    ActivityDefinition, RuntimeError,
};
use super::{NATIVE_CATALOG_ADAPTER, NATIVE_CATALOG_SOURCE_ROLE, NATIVE_CATALOG_VERSION};

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct CatalogParameters {
    pub input: NativeInputBinding,
    pub parents: Vec<NativeInputBinding>,
    pub max_import_workers: Option<u32>,
}

impl CatalogParameters {
    pub(super) fn input_ids(&self) -> BTreeSet<String> {
        std::iter::once(&self.input)
            .chain(&self.parents)
            .map(|input| input.capability.id.clone())
            .collect()
    }
}

pub fn native_catalog_activity(
    request: &StructureRequest,
    capture: &SourceCaptureRef,
    input: &CapabilityEntry,
    max_import_workers: Option<u32>,
) -> Result<ActivityDefinition, RuntimeError> {
    native_catalog_activity_with_parents(request, capture, input, Vec::new(), max_import_workers)
}

pub(super) fn native_catalog_activity_with_parents(
    request: &StructureRequest,
    capture: &SourceCaptureRef,
    input: &CapabilityEntry,
    parents: Vec<NativeInputBinding>,
    max_import_workers: Option<u32>,
) -> Result<ActivityDefinition, RuntimeError> {
    capture
        .validate()
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    let role = if input.native_roles.contains(BLUESTORE_CANDIDATE_ROLE) {
        if input.capability.kind == CapabilityKind::Namespace {
            return Err(RuntimeError::InvalidDefinition);
        }
        BLUESTORE_CANDIDATE_ROLE
    } else {
        NATIVE_CATALOG_SOURCE_ROLE
    };
    if max_import_workers == Some(0)
        || capture.source.case_id != request.case_id
        || !matches!(
            input.capability.kind,
            CapabilityKind::AcquiredBytes | CapabilityKind::BlockRange | CapabilityKind::Namespace
        )
        || input.capability.revision != capture.source.revision
        || (input.capability.view_id != canonical_identity("registered-source-view-v1", capture)?
            && input.capability.view_id != canonical_identity("native-source-view-v1", capture)?
            && !(input.capability.target_id == canonical_identity("source-capture-v1", capture)?
                && input.native_roles.contains(role)))
    {
        return Err(RuntimeError::InvalidDefinition);
    }
    input.validate()?;
    let subject = ActivitySubject::Source {
        capture: capture.clone(),
    };
    let parameters = CatalogParameters {
        input: NativeInputBinding {
            capture: capture.clone(),
            capability: input.capability.clone(),
        },
        parents,
        max_import_workers,
    };
    let definition = ActivityDefinition {
        work: WorkIdentity {
            operation_id: super::operation::operation_id(input.capability.kind, role).into(),
            adapter_id: NATIVE_CATALOG_ADAPTER.into(),
            adapter_version: NATIVE_CATALOG_VERSION.into(),
            goal_id: canonical_identity("structure-goals-v1", &request.goals)?,
            input_capability_versions: parameters.input_ids(),
            selector_sha256: subject
                .selector_digest()
                .map_err(|_| RuntimeError::InvalidDefinition)?,
            version_witness_sha256: canonical_identity_digest(
                "native-catalog-input-v1",
                &parameters,
            )?,
            scope_witness_sha256: canonical_identity_digest("binding-scope-v1", &input.scope_id)?,
            ordering: OrderingRequirement::Unordered,
            policy_version: NATIVE_CATALOG_VERSION.into(),
        },
        stage: StructureStage::TargetPlanning,
        subject,
        scope_id: input.scope_id.clone(),
        required_capabilities: std::iter::once(&parameters.input)
            .chain(&parameters.parents)
            .map(|input| input.capability.kind)
            .collect(),
        requested_coverage: None,
        dependencies: BTreeSet::new(),
        parameters: serde_json::to_value(parameters)
            .map_err(|_| RuntimeError::InvalidDefinition)?,
    };
    definition.validate()?;
    Ok(definition)
}

pub(super) fn published_catalog_activity(
    request: &StructureRequest,
    capture: &SourceCaptureRef,
    input: &CapabilityEntry,
) -> Result<ActivityDefinition, RuntimeError> {
    let mut activity = native_catalog_activity(request, capture, input, None)?;
    activity.work.operation_id = super::operation::query_operation_id(input.capability.kind).into();
    activity.parameters = serde_json::to_value(NativeInputBinding {
        capture: capture.clone(),
        capability: input.capability.clone(),
    })
    .map_err(|_| RuntimeError::InvalidDefinition)?;
    activity.validate()?;
    Ok(activity)
}
