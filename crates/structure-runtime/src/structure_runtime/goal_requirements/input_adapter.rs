mod definition;
mod output;

use domain::structure::{CapabilityKind, StructureGoal, StructureStage};

use super::super::{
    native_catalog::NATIVE_CATALOG_NAMESPACE_ROLE,
    native_ceph::{NATIVE_CEPH_PUBLISHED_ROLE, NATIVE_CEPH_SOURCE_ROLE},
    ActivityDefinition, ActivityOutput, BindingContext, BindingDecision, ExecutableDescriptor,
    ExecutableRegistry, ExecutionContext, RuntimeError, StructureOperation,
};

pub(in crate::structure_runtime) const ADAPTER: &str = "layer-analysis-inputs";
pub(in crate::structure_runtime) use output::{validate_inputs, validate_output};

pub(super) fn register(registry: &mut ExecutableRegistry) -> Result<(), RuntimeError> {
    for (kind, role, operation) in [
        (
            CapabilityKind::Namespace,
            NATIVE_CATALOG_NAMESPACE_ROLE,
            "bind-namespace-analysis-inputs",
        ),
        (
            CapabilityKind::MemberMetadata,
            NATIVE_CEPH_PUBLISHED_ROLE,
            "bind-published-analysis-inputs",
        ),
        (
            CapabilityKind::MemberMetadata,
            NATIVE_CEPH_SOURCE_ROLE,
            "bind-native-analysis-inputs",
        ),
    ] {
        registry.register(Box::new(InputOperation {
            kind,
            role,
            operation,
        }))?;
    }
    Ok(())
}

struct InputOperation {
    kind: CapabilityKind,
    role: &'static str,
    operation: &'static str,
}

impl StructureOperation for InputOperation {
    fn descriptor(&self) -> ExecutableDescriptor {
        ExecutableDescriptor {
            adapter_id: ADAPTER.into(),
            adapter_version: "layer-analysis-inputs/2".into(),
            operation_id: self.operation.into(),
            stage: StructureStage::IdentityBinding,
            input_kind: self.kind,
            input_role: self.role.into(),
        }
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
        if !context.request.goals.contains(&StructureGoal::Analyze) {
            return Ok(BindingDecision::NotMatched);
        }
        let plan = super::validate_analysis_profiles(
            &context.request.goals,
            &context.request.analysis_profiles,
        )?;
        if plan.layers.is_empty()
            || (!context.request.targets.is_empty()
                && !context.request.targets.iter().any(|target| {
                    target
                        .identity()
                        .is_ok_and(|id| id == context.changed.capability.target_id)
                        || super::consumers::namespace_matches(target, &context.changed.capability)
                }))
        {
            return Ok(BindingDecision::NotMatched);
        }
        let Some(capture) = context.source_capture_for_view(&context.changed.capability.view_id)?
        else {
            return Ok(BindingDecision::NotMatched);
        };
        Ok(BindingDecision::Bound(vec![definition::build(
            self.descriptor(),
            context.changed,
            capture,
            &context.request.analysis_profiles,
        )?]))
    }

    fn execute(
        &self,
        activity: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        output::execute(activity, context)
    }

    fn restore(
        &self,
        activity: &ActivityDefinition,
        output: &ActivityOutput,
        context: &ExecutionContext<'_>,
    ) -> Result<(), RuntimeError> {
        output::restore(activity, output, context)
    }
}
