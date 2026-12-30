use domain::structure::{
    canonical_identity_digest, CapabilityIntegrity, CapabilityKind, ConflictReason,
    SourceCaptureRef, StructureGoal, StructureStage, TargetSelector, VersionSelection,
};
use persistence_sqlite::repositories::SourceRevisionRepo;

use super::super::{
    ActivityDefinition, ActivityOutput, BindingContext, BindingDecision, BindingPage,
    ExecutableDescriptor, ExecutionContext, RuntimeError, StructureOperation,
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
        Ok(self.bind_page(context, 0, usize::MAX)?.decision)
    }

    fn bind_page(
        &self,
        context: &BindingContext<'_>,
        position: u32,
        limit: usize,
    ) -> Result<BindingPage, RuntimeError> {
        let not_matched = || BindingPage {
            decision: BindingDecision::NotMatched,
            next_position: None,
        };
        if !range::requires_range(context.request) {
            return Ok(not_matched());
        }
        match &context.request.version_selection {
            VersionSelection::Current => {}
            VersionSelection::Exact { view_id }
                if view_id == &context.changed.capability.view_id => {}
            VersionSelection::Exact { .. }
            | VersionSelection::Historical { .. }
            | VersionSelection::Storage { .. } => {
                return Ok(not_matched());
            }
        }
        let captures = context
            .admitted_captures
            .values()
            .filter(|capture| {
                derived::source_role(capture)
                    .is_ok_and(|role| context.changed.native_roles.contains(&role))
            })
            .collect::<Vec<_>>();
        let [capture] = captures.as_slice() else {
            return Err(derived::conflict(ConflictReason::MemberIdentity));
        };
        range::bind_target_page(context, self.descriptor(), capture, position, limit)
    }

    fn execute(
        &self,
        activity: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        if context.request.goals.contains(&StructureGoal::DeepVerify)
            && !context.batch.requires_input_verification()
        {
            return Err(RuntimeError::InvalidDefinition);
        }
        let parameters: RegisteredParameters = serde_json::from_value(activity.parameters.clone())
            .map_err(|_| RuntimeError::InvalidDefinition)?;
        let capture = capture(activity, context, &parameters)?;
        let version = derived::version(&context.connection, &capture)?;
        let view_id = derived::view_id(&context.connection, &capture)?;
        let target = activity
            .subject
            .target()
            .ok_or(RuntimeError::InvalidDefinition)?;
        if target.view_id() != view_id {
            return Err(derived::conflict(ConflictReason::NativeVersion));
        }
        match &context.request.version_selection {
            VersionSelection::Current => {}
            VersionSelection::Exact { view_id: selected } if selected == &view_id => {}
            _ => return Err(derived::conflict(ConflictReason::NativeVersion)),
        }
        let TargetSelector::Block { range, .. } = target else {
            return Err(RuntimeError::InvalidDefinition);
        };
        let range = *range;
        let prepared = derived_plan::build(activity, context, &parameters.source, range)?;
        let read_plan = prepared.plan().clone();
        let proof = range::verify_range(
            activity,
            context,
            &parameters,
            range,
            &version.adapter_version,
            Some(prepared),
        )?;
        proof
            .validate()
            .map_err(super::super::proof_state::classify)?;
        if derived::version(&context.connection, &capture)? != version {
            return Err(derived::conflict(ConflictReason::NativeVersion));
        }
        let integrity = CapabilityIntegrity::NativeVerified {
            verifier_id: "registered-derived-range/1".into(),
            witness_digest: canonical_identity_digest(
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
        output.read_plan = Some(read_plan);
        Ok(output)
    }
}

fn capture(
    activity: &ActivityDefinition,
    context: &ExecutionContext<'_>,
    parameters: &RegisteredParameters,
) -> Result<SourceCaptureRef, RuntimeError> {
    let (_, content) = SourceRevisionRepo::new(&context.connection)
        .current(&parameters.source.case_id, &parameters.source.source_id)?;
    let capture = SourceCaptureRef::new(parameters.source.clone(), content.acquisition_id)
        .map_err(|_| RuntimeError::InvalidDefinition)?;
    if !context.request.source_scope.contains(&capture) {
        let id = activity
            .work
            .input_capability_versions
            .first()
            .ok_or(RuntimeError::InvalidDefinition)?;
        let proof = context
            .input_proofs
            .get(id)
            .ok_or(RuntimeError::InvalidDefinition)?;
        proof
            .validate()
            .map_err(super::super::proof_state::classify)?;
        if proof.source_revision() != &capture.source {
            return Err(RuntimeError::InvalidDefinition);
        }
    }
    Ok(capture)
}
