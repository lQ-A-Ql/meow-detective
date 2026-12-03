use domain::structure::{CapabilityKind, StructureStage, VersionSelection};

use super::{
    super::{
        ActivityDefinition, ActivityOutput, BindingContext, BindingDecision, ExecutableDescriptor,
        ExecutionContext, RuntimeError, StructureOperation,
    },
    NATIVE_CATALOG_ADAPTER, NATIVE_CATALOG_VERSION, NATIVE_PUBLISHED_SOURCE_ROLE,
};

pub(super) struct PublishedCatalogOperation {
    pub kind: CapabilityKind,
}

impl StructureOperation for PublishedCatalogOperation {
    fn descriptor(&self) -> ExecutableDescriptor {
        ExecutableDescriptor {
            adapter_id: NATIVE_CATALOG_ADAPTER.into(),
            adapter_version: NATIVE_CATALOG_VERSION.into(),
            operation_id: super::operation::query_operation_id(self.kind).into(),
            stage: StructureStage::TargetPlanning,
            input_kind: self.kind,
            input_role: NATIVE_PUBLISHED_SOURCE_ROLE.into(),
        }
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
        if context
            .changed
            .native_roles
            .contains(super::published_seed::METADATA_ONLY_ROLE)
            || !super::operation::needs_catalog(context)
        {
            return Ok(BindingDecision::NotMatched);
        }
        match &context.request.version_selection {
            VersionSelection::Current | VersionSelection::Historical { .. } => {}
            VersionSelection::Exact { view_id }
                if view_id == &context.changed.capability.view_id => {}
            _ => return Ok(BindingDecision::NotMatched),
        }
        let Some(capture) = context.source_capture_for_view(&context.changed.capability.view_id)?
        else {
            return Err(RuntimeError::InvalidDefinition);
        };
        Ok(BindingDecision::Bound(vec![
            super::definition::published_catalog_activity(
                context.request,
                capture,
                context.changed,
            )?,
        ]))
    }

    fn execute(
        &self,
        activity: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        super::published_execution::execute(activity, context)
    }
}
