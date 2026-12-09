use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use super::{super::ActivityDag, DemandPlan, TargetControlError, TargetControlResult};

#[derive(Default)]
pub struct ActivityCancellation {
    tokens: BTreeMap<String, Arc<AtomicBool>>,
}

#[derive(Debug, Default, PartialEq, Eq)]
pub struct CancellationChanges {
    pub cancelled_work: BTreeSet<String>,
    pub retained_work: BTreeSet<String>,
}

impl ActivityCancellation {
    pub(crate) fn token(
        &mut self,
        dag: &ActivityDag,
        plan: &DemandPlan,
        work_key: &str,
    ) -> TargetControlResult<Arc<AtomicBool>> {
        if dag.get(work_key).is_none() {
            return Err(TargetControlError::UnknownActivity(work_key.into()));
        }
        let needed = plan.needs(work_key);
        let token = self.tokens.entry(work_key.into()).or_default();
        if needed && token.load(Ordering::Acquire) {
            return Err(TargetControlError::CancelledWorkReused);
        }
        if !needed {
            token.store(true, Ordering::Release);
        }
        Ok(token.clone())
    }

    /// Only tokens with no remaining consumer are signalled. Run cancellation stays caller-owned.
    pub fn synchronize(&mut self, plan: &DemandPlan) -> TargetControlResult<CancellationChanges> {
        let mut changes = CancellationChanges::default();
        for (key, token) in &self.tokens {
            if plan.needs(key) {
                if token.load(Ordering::Acquire) {
                    return Err(TargetControlError::CancelledWorkReused);
                }
                changes.retained_work.insert(key.clone());
            } else if !token.swap(true, Ordering::AcqRel) {
                changes.cancelled_work.insert(key.clone());
            }
        }
        Ok(changes)
    }

    pub fn cancel_run(&self) {
        for token in self.tokens.values() {
            token.store(true, Ordering::Release);
        }
    }

    pub fn completed(&mut self, work_key: &str) {
        self.tokens.remove(work_key);
    }
}
