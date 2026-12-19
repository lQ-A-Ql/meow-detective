use super::{PayloadBudget, PayloadLease, SchedulerSnapshot};
use std::collections::{BTreeMap, BTreeSet};

pub(super) struct CoordinatorState<R> {
    pub(super) submitted: usize,
    pub(super) completed: usize,
    pub(super) next_apply: usize,
    pub(super) in_flight_items: usize,
    pub(super) pending: BTreeMap<usize, (R, PayloadLease)>,
    pub(super) skipped: BTreeSet<usize>,
}

impl<R> Default for CoordinatorState<R> {
    fn default() -> Self {
        Self {
            submitted: 0,
            completed: 0,
            next_apply: 0,
            in_flight_items: 0,
            pending: BTreeMap::new(),
            skipped: BTreeSet::new(),
        }
    }
}

impl<R> CoordinatorState<R> {
    pub(super) fn outstanding(&self) -> usize {
        self.submitted - self.next_apply
    }

    pub(super) fn snapshot(&self, budget: &PayloadBudget) -> SchedulerSnapshot {
        let snapshot = SchedulerSnapshot {
            submitted: self.submitted,
            completed: self.completed,
            in_flight_items: self.in_flight_items,
            in_flight_bytes: budget.current(),
            pending_items: self.pending.len() + self.skipped.len(),
            outstanding_items: self.outstanding(),
            retained_bytes: budget.current(),
        };
        tracing::trace!(
            pending_items = snapshot.pending_items,
            outstanding_items = snapshot.outstanding_items,
            retained_bytes = snapshot.retained_bytes,
            "Analysis extraction bounded window"
        );
        snapshot
    }
}
