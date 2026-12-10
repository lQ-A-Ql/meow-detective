use std::collections::BTreeMap;

use domain::structure::{
    canonical_identity, StructureGoalFailure, StructureGoalResult, TargetFailure,
};

use super::{OutcomeReport, Result};

pub(super) fn apply(report: &mut OutcomeReport, goals: Vec<StructureGoalResult>) -> Result<()> {
    let consumers = report
        .sources
        .iter()
        .filter_map(|(source, outcome)| {
            outcome.capture.as_ref().map(|capture| {
                canonical_identity("source-capture-v1", capture)
                    .map(|consumer| (consumer, source.clone()))
            })
        })
        .collect::<std::result::Result<BTreeMap<_, _>, _>>()?;
    for goal in goals {
        let Some(StructureGoalFailure::Target { failure }) = goal.error else {
            continue;
        };
        let Some(source) = consumers.get(&goal.consumer_id) else {
            continue;
        };
        let outcome = report
            .sources
            .get_mut(source)
            .expect("indexed source outcome must exist");
        if outcome.published.is_none() && outcome.failure.is_none() {
            let failed = !matches!(
                failure,
                TargetFailure::RequiredDependencyFailed | TargetFailure::Cancelled { .. }
            );
            outcome.failure = Some(failure);
            if failed {
                super::add(&mut report.counts, 0, 0, 1)?;
            }
        }
    }
    Ok(())
}
