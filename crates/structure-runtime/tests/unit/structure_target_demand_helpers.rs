use super::*;

impl DemandPlan {
    pub(crate) fn build(
        request: &StructureRequest,
        dag: &ActivityDag,
        consumers: &TargetConsumers,
        active_targets: BTreeSet<String>,
        cancelled_targets: BTreeSet<String>,
    ) -> TargetControlResult<Self> {
        if request
            .identity()
            .map_err(|_| TargetControlError::InvalidRequest)?
            != consumers.request_id
            || !active_targets.is_disjoint(&cancelled_targets)
        {
            return Err(TargetControlError::ScopeMismatch);
        }
        Self::build_validated(request, dag, consumers, active_targets, cancelled_targets)
    }
}
