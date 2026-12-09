use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{
    CancellationScope, CapabilityKind, StructureRequest, TargetCoverage, TargetFailure,
    TargetResult, TargetSelector, TargetStatus,
};

use super::{super::ActivityDag, DemandPlan, TargetControlError, TargetControlResult};

impl DemandPlan {
    /// Shared work may retain capabilities while cancelled targets publish no success result.
    pub fn retain_target_results(&self, results: &mut Vec<TargetResult>) {
        results.retain(|result| self.active_targets.contains(&result.target_id));
    }

    pub(crate) fn cancelled_results(
        &self,
        request: &StructureRequest,
        dag: &ActivityDag,
    ) -> TargetControlResult<Vec<TargetResult>> {
        let mut selectors = BTreeMap::new();
        for target in &request.targets {
            selectors.insert(
                target
                    .identity()
                    .map_err(|_| TargetControlError::InvalidRequest)?,
                target.clone(),
            );
        }
        if request.targets.is_empty() {
            for (_, definition) in dag.definitions() {
                if let Some(target) = definition.subject.target() {
                    selectors.insert(
                        target
                            .identity()
                            .map_err(|_| TargetControlError::InvalidRequest)?,
                        target.clone(),
                    );
                }
            }
        }
        self.cancelled_targets
            .iter()
            .filter_map(|id| selectors.get(id).map(|target| cancelled(id, target)))
            .collect()
    }
}

fn cancelled(id: &str, target: &TargetSelector) -> TargetControlResult<TargetResult> {
    let result = TargetResult {
        target_id: id.into(),
        status: TargetStatus::Cancelled,
        required_capabilities: BTreeSet::from([required_capability(target)]),
        coverage: TargetCoverage::Unresolved(target.clone()),
        evidence_ids: BTreeSet::new(),
        error: Some(TargetFailure::Cancelled {
            scope: CancellationScope::Target,
        }),
    };
    result
        .validate()
        .map_err(|_| TargetControlError::InvalidRequest)?;
    Ok(result)
}

pub(super) fn required_capability(target: &TargetSelector) -> CapabilityKind {
    match target {
        TargetSelector::Block { .. } => CapabilityKind::BlockRange,
        TargetSelector::File { .. } => CapabilityKind::FileRange,
        TargetSelector::Object { .. } => CapabilityKind::ObjectRange,
        TargetSelector::Key { .. } => CapabilityKind::KeyRange,
        TargetSelector::Namespace { .. } => CapabilityKind::Namespace,
        TargetSelector::Event { .. } => CapabilityKind::EventRange,
        TargetSelector::Runtime { .. } => CapabilityKind::RuntimeState,
    }
}
