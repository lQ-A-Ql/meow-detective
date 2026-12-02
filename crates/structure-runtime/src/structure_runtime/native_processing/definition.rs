use std::collections::BTreeSet;

use domain::structure::{
    canonical_identity_digest, ActivitySubject, CapabilityKind, OrderingRequirement, WorkIdentity,
};

use super::{
    super::{ActivityDefinition, RuntimeError, StructureOperation},
    binding::{matches_request, validate_input, Parameters, ProcessingOperation},
    NATIVE_PROCESSING_VERSION,
};

pub(super) fn build(
    operation: &ProcessingOperation,
    scope_id: &str,
    parameters: Parameters,
) -> Result<ActivityDefinition, RuntimeError> {
    validate_input(&parameters.capture, &parameters.input)?;
    let subject = ActivitySubject::Source {
        capture: parameters.capture.clone(),
    };
    let descriptor = operation.descriptor();
    let definition = ActivityDefinition {
        work: WorkIdentity {
            operation_id: descriptor.operation_id,
            adapter_id: descriptor.adapter_id,
            adapter_version: descriptor.adapter_version,
            goal_id: operation.kind.as_str().into(),
            input_capability_versions: BTreeSet::from([parameters.input.id.clone()]),
            selector_sha256: subject
                .selector_digest()
                .map_err(|_| RuntimeError::InvalidDefinition)?,
            version_witness_sha256: canonical_identity_digest(
                "native-processing-input-v1",
                &(&parameters.input, &parameters.settings),
            )?,
            scope_witness_sha256: canonical_identity_digest("binding-scope-v1", &scope_id)?,
            ordering: OrderingRequirement::Unordered,
            policy_version: NATIVE_PROCESSING_VERSION.into(),
        },
        stage: descriptor.stage,
        subject,
        scope_id: scope_id.into(),
        required_capabilities: BTreeSet::from([CapabilityKind::Namespace]),
        requested_coverage: None,
        dependencies: BTreeSet::new(),
        parameters: serde_json::to_value(parameters)
            .map_err(|_| RuntimeError::InvalidDefinition)?,
    };
    definition.validate()?;
    Ok(definition)
}

pub(super) fn parameters(
    operation: &ProcessingOperation,
    activity: &ActivityDefinition,
    context: &super::super::ExecutionContext<'_>,
) -> Result<Parameters, RuntimeError> {
    let parameters: Parameters = serde_json::from_value(activity.parameters.clone())
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    operation.platform(&parameters.capture, &parameters.native_roles)?;
    if !matches_request(context.request, &parameters.input.view_id)
        || parameters.capture.source.case_id != context.request.case_id
        || parameters.settings
            != operation.settings(&parameters.capture, &context.request.resource_policy)?
        || build(operation, &activity.scope_id, parameters.clone())? != *activity
    {
        return Err(RuntimeError::InvalidDefinition);
    }
    if let Some(proof) = context.input_proofs.get(&parameters.input.id) {
        proof
            .validate()
            .map_err(super::super::proof_state::classify)?;
        if proof.source_revision() != &parameters.capture.source {
            return Err(RuntimeError::InvalidDefinition);
        }
    }
    Ok(parameters)
}
