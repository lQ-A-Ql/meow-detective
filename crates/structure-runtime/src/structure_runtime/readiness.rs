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
    dispatch_wait: BTreeMap<String, DispatchWait>,
    admission_retries: BTreeMap<String, (u32, Instant)>,
}

#[derive(Clone, Copy)]
pub(super) enum DispatchDeferral {
    Backoff,
    Publication,
    Resources,
}

struct DispatchWait {
    queued_at: Instant,
    backoff: bool,
    publication: bool,
    resources: bool,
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
                self.defer_ready(key.clone());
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
        self.dispatch_wait.remove(key);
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
                    self.defer_ready(dependent);
                }
            } else {
                self.ready.remove(&dependent);
                self.dispatch_wait.remove(&dependent);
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
        if tracing::enabled!(target: "meow_import_postprocess", tracing::Level::TRACE) {
            self.begin_dispatch_wait(&key, Instant::now());
        }
        self.ready.insert(key);
    }

    fn begin_dispatch_wait(&mut self, key: &str, queued_at: Instant) {
        if !self.dispatch_wait.contains_key(key) {
            self.dispatch_wait.insert(
                key.to_owned(),
                DispatchWait {
                    queued_at,
                    backoff: false,
                    publication: false,
                    resources: false,
                },
            );
        }
    }

    pub(super) fn note_dispatch_deferral(&mut self, key: &str, reason: DispatchDeferral) {
        if let Some(wait) = self.dispatch_wait.get_mut(key) {
            match reason {
                DispatchDeferral::Backoff => wait.backoff = true,
                DispatchDeferral::Publication => wait.publication = true,
                DispatchDeferral::Resources => wait.resources = true,
            }
        }
    }

    pub(super) fn finish_dispatch_wait(&mut self, key: &str, operation: &str) {
        if let Some(wait) = self.dispatch_wait.remove(key) {
            tracing::trace!(
                target: "meow_import_postprocess",
                stage = "activityDispatchWait",
                operation,
                wait_ns = u64::try_from(wait.queued_at.elapsed().as_nanos()).unwrap_or(u64::MAX),
                saw_backoff = wait.backoff,
                saw_publication = wait.publication,
                saw_resource_busy = wait.resources,
                "activity dispatched after entering the ready queue"
            );
        }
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

    pub(super) fn admission_retry_count(&self, key: &str) -> u32 {
        self.admission_retries
            .get(key)
            .map_or(0, |(attempts, _)| *attempts)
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
