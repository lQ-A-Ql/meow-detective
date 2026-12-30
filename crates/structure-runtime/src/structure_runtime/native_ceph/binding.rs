use std::collections::BTreeSet;

use domain::structure::{
    canonical_blake3, ActivitySubject, CapabilityKind, OrderingRequirement, StructureGoal,
    StructureStage, VersionSelection, WorkIdentity,
};
use serde_json::Value;

use super::super::{
    native_discovery::NativeInputBinding, ActivityDefinition, BindingContext, ExecutableDescriptor,
    ExecutionContext, RuntimeError,
};

pub(super) fn descriptor(
    adapter: &str,
    operation: &str,
    role: &str,
    stage: StructureStage,
) -> ExecutableDescriptor {
    ExecutableDescriptor {
        adapter_id: adapter.into(),
        adapter_version: super::NATIVE_CEPH_VERSION.into(),
        operation_id: operation.into(),
        stage,
        input_kind: CapabilityKind::MemberMetadata,
        input_role: role.into(),
    }
}

pub(super) fn needed(context: &BindingContext<'_>) -> bool {
    matches!(
        context.request.version_selection,
        VersionSelection::Current | VersionSelection::Storage { .. }
    ) && context.request.goals.iter().any(|goal| {
        matches!(
            goal,
            StructureGoal::Inventory | StructureGoal::Analyze | StructureGoal::NamespaceQuery
        )
    })
}

pub(super) fn definition(
    descriptor: ExecutableDescriptor,
    scope: &str,
    inputs: &[NativeInputBinding],
    dependencies: BTreeSet<String>,
    parameters: Value,
) -> Result<ActivityDefinition, RuntimeError> {
    let subject = if descriptor.adapter_id == "native-ceph-source" {
        let [input] = inputs else {
            return Err(RuntimeError::InvalidDefinition);
        };
        ActivitySubject::Source {
            capture: input.capture.clone(),
        }
    } else {
        NativeInputBinding::subject(inputs, &descriptor)?
    };
    let definition = ActivityDefinition {
        work: WorkIdentity {
            adapter_id: descriptor.adapter_id,
            adapter_version: descriptor.adapter_version,
            operation_id: descriptor.operation_id,
            goal_id: "native-ceph-reconstruction".into(),
            input_capability_versions: inputs
                .iter()
                .map(|input| input.capability.id.clone())
                .collect(),
            selector_blake3: subject
                .selector_digest()
                .map_err(|_| RuntimeError::InvalidDefinition)?,
            version_witness_blake3: canonical_blake3(
                "native-ceph-activity-inputs-v1",
                &(inputs, &parameters),
            )?,
            scope_witness_digest: canonical_blake3("binding-scope-v1", &scope)?,
            ordering: OrderingRequirement::Unordered,
            policy_version: super::NATIVE_CEPH_VERSION.into(),
        },
        subject,
        stage: descriptor.stage,
        scope_id: scope.into(),
        required_capabilities: inputs.iter().map(|input| input.capability.kind).collect(),
        requested_coverage: None,
        dependencies,
        parameters,
    };
    definition.validate()?;
    Ok(definition)
}

pub(super) fn validate_inputs(
    inputs: &[NativeInputBinding],
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
) -> Result<(), RuntimeError> {
    if matches!(activity.subject, ActivitySubject::InputSet { .. })
        && !NativeInputBinding::matches_set(inputs, &activity.subject)
    {
        return Err(RuntimeError::InvalidDefinition);
    }
    let mut ids = BTreeSet::new();
    let mut captures = BTreeSet::new();
    for input in inputs {
        input
            .capability
            .validate()
            .map_err(|_| RuntimeError::InvalidDefinition)?;
        if input.capture.source.case_id != context.request.case_id
            || !ids.insert(&input.capability.id)
            || !captures.insert((
                &input.capture.source.source_id,
                input.capture.source.revision,
            ))
            || !activity
                .work
                .input_capability_versions
                .contains(&input.capability.id)
            || input.capability.revision != input.capture.source.revision
        {
            return Err(RuntimeError::InvalidDefinition);
        }
        match context.input_proofs.get(&input.capability.id) {
            Some(proof) => {
                proof
                    .validate()
                    .map_err(super::super::proof_state::classify)?;
                if proof.source_revision() != &input.capture.source {
                    return Err(RuntimeError::InvalidDefinition);
                }
            }
            None if input.capability.kind == CapabilityKind::Namespace
                && context.request.source_scope.contains(&input.capture) => {}
            None => return Err(RuntimeError::InvalidDefinition),
        }
        super::evidence::require_capture(&context.connection, &input.capture)?;
    }
    Ok(())
}

pub(super) fn seal(
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
    result: super::NativeCephResult,
) -> Result<super::super::ActivityOutput, RuntimeError> {
    use source_kernel::source_runtime::SourceReadScope;
    let scope = if result.is_derived() {
        evidence_access::structure_access::acquire_registered_scope(
            &context.connection,
            context.case_root,
            &result.source_capture().source,
        )
        .map_err(super::super::registered::target_error)?
    } else {
        SourceReadScope::acquire(context.case_root, &result.source_capture().source)
            .map_err(super::super::proof_state::classify)?
    };
    context.native_snapshot(
        activity,
        scope,
        super::super::NativeActivityResult::Ceph(result),
    )
}
