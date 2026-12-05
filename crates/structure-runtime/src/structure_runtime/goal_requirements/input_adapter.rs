mod definition;
mod output;
mod pages;

use domain::structure::{CapabilityKind, StructureGoal, StructureStage};

use super::super::{
    native_catalog::NATIVE_CATALOG_NAMESPACE_ROLE,
    native_ceph::{NATIVE_CEPH_PUBLISHED_ROLE, NATIVE_CEPH_SOURCE_ROLE},
    ActivityDefinition, ActivityOutput, BindingContext, BindingDecision, ExecutableDescriptor,
    ExecutableRegistry, ExecutionContext, RuntimeError, StructureOperation,
};

pub(in crate::structure_runtime) const ADAPTER: &str = "layer-analysis-inputs";
pub(in crate::structure_runtime) const GUEST_OPERATION: &str = "bind-guest-analysis-inputs";
pub(in crate::structure_runtime) const GUEST_PAGE_ROLE: &str = "guest-linux-input-page";
pub(in crate::structure_runtime) use output::{validate_inputs, validate_output};
pub(in crate::structure_runtime) use pages::read_page;

pub(in crate::structure_runtime) fn register(
    registry: &mut ExecutableRegistry,
) -> Result<(), RuntimeError> {
    for (kind, role, operation) in [
        (
            CapabilityKind::Namespace,
            "guest-linux-artifacts",
            GUEST_OPERATION,
        ),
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
            adapter_version: "layer-analysis-inputs/4".into(),
            operation_id: self.operation.into(),
            stage: StructureStage::IdentityBinding,
            input_kind: self.kind,
            input_role: self.role.into(),
        }
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
        Ok(self.bind_page(context, 0, usize::MAX)?.decision)
    }

    fn bind_page(
        &self,
        context: &BindingContext<'_>,
        position: u32,
        _limit: usize,
    ) -> Result<super::super::BindingPage, RuntimeError> {
        let not_matched = || super::super::BindingPage {
            decision: BindingDecision::NotMatched,
            next_position: None,
        };
        if !context.request.goals.contains(&StructureGoal::Analyze) {
            return Ok(not_matched());
        }
        let plan = super::validate_analysis_profiles(
            &context.request.goals,
            &context.request.analysis_profiles,
        )?;
        if plan.layers.is_empty() || !selected(context) {
            return Ok(not_matched());
        }
        if self.operation == GUEST_OPERATION {
            if !plan
                .layers
                .contains(&super::super::LayerAnalysisProfile::GuestLinuxArtifacts)
                || context.changed.native_roles.contains(GUEST_PAGE_ROLE)
            {
                return Ok(not_matched());
            }
            return pages::page(self, context, position);
        }
        let Some(capture) = context.source_capture_for_view(&context.changed.capability.view_id)?
        else {
            return Ok(not_matched());
        };
        let definition = definition::build(
            self.descriptor(),
            context.changed,
            capture,
            &context.request.analysis_profiles,
            None,
            None,
        )?;
        Ok(super::super::BindingPage {
            decision: BindingDecision::Bound(vec![definition]),
            next_position: None,
        })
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

fn selected(context: &BindingContext<'_>) -> bool {
    context.request.targets.is_empty()
        || context
            .request
            .targets
            .iter()
            .filter(|target| context.target_selected(target))
            .any(|target| {
                target
                    .identity()
                    .is_ok_and(|id| id == context.changed.capability.target_id)
                    || super::consumers::namespace_matches(target, &context.changed.capability)
            })
}
