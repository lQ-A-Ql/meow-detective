use std::collections::BTreeSet;

use domain::structure::{
    canonical_identity_digest, ActivitySubject, CapabilityRef, OrderingRequirement,
    SourceCaptureRef, WorkIdentity,
};
use serde::{Deserialize, Serialize};

use super::super::super::{
    frontier::CapabilityEntry, ActivityDefinition, ExecutableDescriptor, RuntimeError,
};

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Parameters {
    pub capture: SourceCaptureRef,
    pub input: CapabilityRef,
    pub profiles: BTreeSet<String>,
}

pub(super) fn build(
    descriptor: ExecutableDescriptor,
    entry: &CapabilityEntry,
    capture: &SourceCaptureRef,
    profiles: &BTreeSet<String>,
) -> Result<ActivityDefinition, RuntimeError> {
    let subject = ActivitySubject::Source {
        capture: capture.clone(),
    };
    let activity = ActivityDefinition {
        work: WorkIdentity {
            operation_id: descriptor.operation_id,
            adapter_id: descriptor.adapter_id,
            adapter_version: descriptor.adapter_version,
            goal_id: canonical_identity_digest("layer-analysis-input-profiles-v1", profiles)?,
            input_capability_versions: BTreeSet::from([entry.capability.id.clone()]),
            selector_sha256: subject
                .selector_digest()
                .map_err(|_| RuntimeError::InvalidDefinition)?,
            version_witness_sha256: canonical_identity_digest(
                "layer-analysis-input-v1",
                &entry.capability,
            )?,
            scope_witness_sha256: canonical_identity_digest("binding-scope-v1", &entry.scope_id)?,
            ordering: OrderingRequirement::Unordered,
            policy_version: "layer-analysis-inputs/2".into(),
        },
        stage: descriptor.stage,
        subject,
        scope_id: entry.scope_id.clone(),
        required_capabilities: BTreeSet::from([entry.capability.kind]),
        requested_coverage: None,
        dependencies: BTreeSet::new(),
        parameters: serde_json::to_value(Parameters {
            capture: capture.clone(),
            input: entry.capability.clone(),
            profiles: profiles.clone(),
        })
        .map_err(|_| RuntimeError::InvalidDefinition)?,
    };
    activity.validate()?;
    Ok(activity)
}
