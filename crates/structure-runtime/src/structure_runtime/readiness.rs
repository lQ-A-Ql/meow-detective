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
    admission_waits: BTreeMap<String, AdmissionWait>,
    publication_waits: BTreeMap<String, Instant>,
}

#[derive(Clone, Copy)]
pub(super) enum DispatchDeferral {
    Backoff,
    Publication,
    Resources,
}

struct AdmissionWait {
    stage: &'static str,
    since: Instant,
    resource_version: u64,
    retry_after: Instant,
    refresh_at: Instant,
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
        self.admission_waits.remove(key);
        self.publication_waits.remove(key);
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
        self.admission_waits.remove(key);
        self.publication_waits.remove(key);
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

    pub(super) fn clear_admission_wait(&mut self, key: &str) {
        self.admission_waits.remove(key);
    }

    pub(super) fn note_publication_wait(&mut self, key: &str) {
        self.publication_waits
            .entry(key.into())
            .or_insert_with(Instant::now);
    }

    pub(super) fn clear_publication_wait(&mut self, key: &str) {
        self.publication_waits.remove(key);
    }

    pub(super) fn publication_wait_expired(&self, key: &str) -> bool {
        self.publication_waits
            .get(key)
            .is_some_and(|since| since.elapsed() >= import_core::pipeline::IMPORT_ADMISSION_TIMEOUT)
    }

    pub(super) fn log_publication_wait_timeout(&self, key: &str) {
        if let Some(since) = self.publication_waits.get(key) {
            tracing::warn!(
                work_key = %key,
                waited_ms = since.elapsed().as_millis() as u64,
                reason = "publication_wait_timeout",
                "Activity publication wait expired"
            );
        }
    }

    pub(super) fn record_progress(&mut self) {
        let now = Instant::now();
        for wait in self.admission_waits.values_mut() {
            wait.since = now;
        }
    }

    pub(super) fn defer_admission(
        &mut self,
        key: &str,
        stage: &'static str,
        resource_version: u64,
    ) {
        let now = Instant::now();
        let since = self
            .admission_waits
            .get(key)
            .filter(|wait| wait.stage == stage)
            .map_or(now, |wait| wait.since);
        self.admission_waits.insert(
            key.into(),
            AdmissionWait {
                stage,
                since,
                resource_version,
                // A failed attempt itself drops leases and generates notifications.
                retry_after: now + Duration::from_millis(100),
                // Host headroom can recover without an in-process release.
                refresh_at: now + Duration::from_secs(1),
            },
        );
    }

    pub(super) fn log_admission_timeout(&self, key: &str) {
        if let Some(wait) = self.admission_waits.get(key) {
            tracing::warn!(
                stage = wait.stage,
                waited_ms = wait.since.elapsed().as_millis() as u64,
                reason = "admission_timeout",
                "Activity resource admission expired"
            );
        }
    }

    pub(super) fn admission_expired(&self, key: &str) -> bool {
        self.admission_waits.get(key).is_some_and(|wait| {
            wait.since.elapsed() >= import_core::pipeline::IMPORT_ADMISSION_TIMEOUT
        })
    }

    pub(super) fn waiting_on_admission(&self, key: &str, resource_version: u64) -> bool {
        self.waiting_on_admission_at(key, resource_version, Instant::now())
    }

    fn waiting_on_admission_at(&self, key: &str, resource_version: u64, now: Instant) -> bool {
        self.admission_waits.get(key).is_some_and(|wait| {
            now < wait.retry_after
                || (resource_version == wait.resource_version && now < wait.refresh_at)
        })
    }

    pub fn pop_blocked(&mut self) -> Option<String> {
        self.blocked.pop_first()
    }
}

#[cfg(test)]
#[path = "../../tests/unit/structure_runtime_readiness.rs"]
mod tests;
