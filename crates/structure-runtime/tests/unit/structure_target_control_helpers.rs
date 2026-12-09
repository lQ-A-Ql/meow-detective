use super::*;
use crate::structure_runtime::{
    target_control::{DemandPlan, TargetConsumers},
    ActivityDag,
};
use domain::structure::StructureRequest;

impl PersistedTargetControl {
    pub(crate) fn demand(
        &self,
        request: &StructureRequest,
        dag: &ActivityDag,
        consumers: &TargetConsumers,
    ) -> TargetControlResult<DemandPlan> {
        let selected = consumers.resolve(self.selection.as_ref())?;
        let cancelled = match &self.cancellation {
            Some(scope) => consumers.resolve(Some(scope))?,
            None => Default::default(),
        };
        let cancelled = selected.intersection(&cancelled).cloned().collect();
        let active = selected.difference(&cancelled).cloned().collect();
        DemandPlan::build(request, dag, consumers, active, cancelled)
    }
}
