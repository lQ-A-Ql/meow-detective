use domain::structure::{
    canonical_identity_digest, CapabilityIntegrity, CapabilityKind, ConflictReason, StructureGoal,
    StructureStage, TargetSelector, VersionSelection,
};

use super::super::{
    ActivityDefinition, ActivityOutput, BindingContext, BindingDecision, ExecutableDescriptor,
    ExecutionContext, RuntimeError, StructureOperation,
};
use super::{derived, derived_plan, range, RegisteredParameters, ADAPTER, VERSION};

pub(super) struct DerivedRangeOperation;

impl StructureOperation for DerivedRangeOperation {
    fn descriptor(&self) -> ExecutableDescriptor {
        ExecutableDescriptor {
            adapter_id: ADAPTER.into(),
            adapter_version: VERSION.into(),
            operation_id: derived::OPERATION.into(),
            stage: StructureStage::SourceFreeze,
            input_kind: CapabilityKind::BlockRange,
            input_role: derived::ROLE.into(),
        }
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
        match &context.request.version_selection {
            VersionSelection::Current => {}
            VersionSelection::Exact { view_id }
                if view_id == &context.changed.capability.view_id => {}
            VersionSelection::Exact { .. } => return Ok(BindingDecision::NotMatched),
            VersionSelection::Historical { .. } => return Err(derived::unsupported()),
        }
        let captures = context
            .request
            .source_scope
            .iter()
            .filter(|capture| {
                derived::source_role(capture)
                    .is_ok_and(|role| context.changed.native_roles.contains(&role))
            })
            .collect::<Vec<_>>();
        let [capture] = captures.as_slice() else {
            return Err(derived::conflict(ConflictReason::MemberIdentity));
        };
        range::bind_targets(context, self.descriptor(), capture)
    }

    fn execute(
        &self,
        activity: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        if !context.request.goals.iter().all(|goal| {
            matches!(
                goal,
                StructureGoal::Inventory | StructureGoal::RangeRead | StructureGoal::DeepVerify
            )
        }) {
            return Err(derived::unsupported());
        }
        if context.request.goals.contains(&StructureGoal::DeepVerify)
            && !context.batch.requires_input_verification()
        {
            return Err(RuntimeError::InvalidDefinition);
        }
        let parameters: RegisteredParameters = serde_json::from_value(activity.parameters.clone())
            .map_err(|_| RuntimeError::InvalidDefinition)?;
        let capture = context
            .request
            .source_scope
            .iter()
            .find(|capture| capture.source == parameters.source)
            .ok_or_else(|| derived::conflict(ConflictReason::MemberIdentity))?;
        let version = derived::version(context.connection, capture)?;
        let view_id = derived::view_id(context.connection, capture)?;
        if activity.target.view_id() != view_id {
            return Err(derived::conflict(ConflictReason::NativeVersion));
        }
        match &context.request.version_selection {
            VersionSelection::Current => {}
            VersionSelection::Exact { view_id: selected } if selected == &view_id => {}
            _ => return Err(derived::conflict(ConflictReason::NativeVersion)),
        }
        let TargetSelector::Block { range, .. } = activity.target else {
            return Err(RuntimeError::InvalidDefinition);
        };
        let read_plan = derived_plan::build(activity, context, &parameters.source, range)?;
        let proof = range::verify_range(
            activity,
            context,
            &parameters,
            range,
            &version.adapter_version,
        )?;
        proof
            .validate()
            .map_err(super::super::proof_state::classify)?;
        if derived::version(context.connection, capture)? != version {
            return Err(derived::conflict(ConflictReason::NativeVersion));
        }
        let integrity = CapabilityIntegrity::NativeVerified {
            verifier_id: "registered-derived-range/1".into(),
            witness_sha256: canonical_identity_digest(
                "registered-derived-read-witness-v1",
                &(
                    &view_id,
                    &version,
                    &proof.receipt().ranges,
                    &proof.receipt().output_sha256,
                    &proof.receipt().adapter_version,
                    &proof.receipt().policy_version,
                ),
            )?,
        };
        let mut output = range::range_output(activity, parameters, range, proof, integrity)?;
        output.read_plan = read_plan;
        Ok(output)
    }
}
