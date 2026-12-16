use std::{collections::BTreeMap, sync::Arc};

use domain::structure::{CapabilityKind, StructureStage};
use import_core::catalog::BitLockerCatalogSelection;
use structure_runtime::structure_runtime::ActivityDefinition;
use structure_runtime::structure_runtime::ActivityOutput;
use structure_runtime::structure_runtime::BindingContext;
use structure_runtime::structure_runtime::BindingDecision;
use structure_runtime::structure_runtime::ExecutableDescriptor;
use structure_runtime::structure_runtime::ExecutionContext;
use structure_runtime::structure_runtime::RuntimeError;
use structure_runtime::structure_runtime::StructureOperation;
use structure_runtime::structure_runtime::UNLOCKED_CATALOG_ADAPTER;
use structure_runtime::structure_runtime::UNLOCKED_CATALOG_ROLE;
use structure_runtime::structure_runtime::UNLOCKED_CATALOG_VERSION;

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
