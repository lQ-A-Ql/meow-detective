use std::{collections::BTreeMap, sync::Arc};

use domain::structure::{CapabilityKind, StructureStage};
use import_core::bitlocker_catalog_service::BitLockerCatalogSelection;
use structure_runtime::structure_runtime::{
    native_unlocked_catalog::{
        UNLOCKED_CATALOG_ADAPTER, UNLOCKED_CATALOG_ROLE, UNLOCKED_CATALOG_VERSION,
    },
    ActivityDefinition, ActivityOutput, BindingContext, BindingDecision, ExecutableDescriptor,
    ExecutionContext, RuntimeError, StructureOperation,
};

pub(super) struct BitLockerCatalogOperation {
    pub selections: Arc<BTreeMap<String, BitLockerCatalogSelection>>,
    pub readers: super::access::BitLockerReaderPort,
    pub kind: CapabilityKind,
}

impl StructureOperation for BitLockerCatalogOperation {
    fn descriptor(&self) -> ExecutableDescriptor {
        ExecutableDescriptor {
            adapter_id: UNLOCKED_CATALOG_ADAPTER.into(),
            adapter_version: UNLOCKED_CATALOG_VERSION.into(),
            operation_id: super::definition::operation_id(self.kind).into(),
            stage: StructureStage::TargetPlanning,
            input_kind: self.kind,
            input_role: UNLOCKED_CATALOG_ROLE.into(),
        }
    }

    fn bind(&self, context: &BindingContext<'_>) -> Result<BindingDecision, RuntimeError> {
        let Some(capture) = context.source_capture_for_view(&context.changed.capability.view_id)?
        else {
            return Ok(BindingDecision::NotMatched);
        };
        let key = domain::structure::canonical_identity("source-capture-v1", capture)?;
        let Some(selection) = self.selections.get(&key) else {
            return Ok(BindingDecision::NotMatched);
        };
        Ok(BindingDecision::Bound(vec![super::definition::definition(
            context.request,
            selection,
            context.changed,
        )?]))
    }

    fn execute(
        &self,
        activity: &ActivityDefinition,
        context: &ExecutionContext<'_>,
    ) -> Result<ActivityOutput, RuntimeError> {
        super::execution::execute(self, activity, context)
    }

    fn restore(
        &self,
        activity: &ActivityDefinition,
        output: &ActivityOutput,
        context: &ExecutionContext<'_>,
    ) -> Result<(), RuntimeError> {
        super::execution::restore(self, activity, output, context)
    }
}
