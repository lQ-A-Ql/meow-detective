use std::{
    collections::{BTreeMap, BTreeSet},
    time::{Duration, Instant},
};

use domain::structure::ActivityState;

use super::{ActivityDag, RuntimeError};

#[derive(Default)]
pub(crate) struct Readiness {
    outstanding: BTreeMap<String, usize>,
    dependents: BTreeMap<String, BTreeSet<String>>,
    ready: BTreeSet<String>,
    blocked: BTreeSet<String>,
    admission_retries: BTreeMap<String, (u32, Instant)>,
}

impl Readiness {
    pub(in crate::structure_runtime) fn register_with_completed(
        &mut self,
        keys: &BTreeSet<String>,
        dag: &ActivityDag,
        states: &BTreeMap<String, ActivityState>,
        completed: &BTreeMap<String, ActivityState>,
    ) -> Result<(), RuntimeError> {
        for key in keys {
            let definition = dag.get(key).ok_or(RuntimeError::MissingDependency)?;
            if states.get(key).is_some_and(|state| state.is_terminal()) {
                continue;
            }
            let mut outstanding = 0usize;
            let mut failed = false;
            for dependency in &definition.dependencies {
                let state = states
                    .get(dependency)
                    .or_else(|| completed.get(dependency))
                    .ok_or(RuntimeError::MissingDependency)?;
                match state {
                    ActivityState::Succeeded => {}
                    ActivityState::Failed | ActivityState::Blocked | ActivityState::Cancelled => {
                        failed = true;
                    }
                    _ => {
                        outstanding += 1;
                        self.dependents
                            .entry(dependency.clone())
                            .or_default()
                            .insert(key.clone());
                    }
                }
            }
            if failed {
                self.blocked.insert(key.clone());
            } else if outstanding == 0 {
                self.ready.insert(key.clone());
            }
            self.outstanding.insert(key.clone(), outstanding);
        }
        Ok(())
    }

    pub fn completed(&mut self, key: &str, state: ActivityState) {
        assert!(
            state.is_terminal(),
            "dependency completion requires a terminal state"
        );
        self.ready.remove(key);
        self.blocked.remove(key);
        self.outstanding.remove(key);
        self.admission_retries.remove(key);
        self.dependents.retain(|_, dependents| {
            dependents.remove(key);
            !dependents.is_empty()
        });
        for dependent in self.dependents.remove(key).unwrap_or_default() {
            if state == ActivityState::Succeeded {
                let count = self
                    .outstanding
                    .get_mut(&dependent)
                    .expect("dependent activity is absent");
                *count = count
                    .checked_sub(1)
                    .expect("activity dependency count underflow");
                if *count == 0 && !self.blocked.contains(&dependent) {
                    self.ready.insert(dependent);
                }
            } else {
                self.ready.remove(&dependent);
                self.blocked.insert(dependent);
            }
        }
    }

    pub fn pop_ready(&mut self) -> Option<String> {
        self.ready.pop_first()
    }

    pub(super) fn ready_len(&self) -> usize {
        self.ready.len()
    }

    pub(in crate::structure_runtime) fn defer_ready(&mut self, key: String) {
        self.ready.insert(key);
    }

    pub(super) fn back_off_admission(&mut self, key: &str) -> bool {
        const MAX_RETRIES: u32 = 8;
        let now = Instant::now();
        let (attempts, ready_at) = self.admission_retries.entry(key.into()).or_insert((0, now));
        if *attempts == MAX_RETRIES {
            return false;
        }
        *ready_at = now + Duration::from_millis(100 << (*attempts).min(5));
        *attempts += 1;
        true
    }

    pub(super) fn waiting_on_backoff(&self, key: &str) -> bool {
        self.admission_retries
            .get(key)
            .is_some_and(|(_, ready_at)| Instant::now() < *ready_at)
    }

    pub fn pop_blocked(&mut self) -> Option<String> {
        self.blocked.pop_first()
    }
}

#[cfg(test)]
#[path = "../../tests/unit/structure_runtime_readiness.rs"]
mod tests;
