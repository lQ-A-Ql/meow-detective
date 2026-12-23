mod lifecycle;
mod limits;
mod messages;
mod preparation;
mod runner;

use std::{
    collections::BTreeSet,
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Arc,
    },
    thread::{Scope, ScopedJoinHandle},
    time::Duration,
};

use crossbeam_channel::{Receiver, Sender, TrySendError};
use domain::structure::{RunOwner, StructureRequest};
use source_kernel::source_runtime::VerificationBatch;

use super::{ExecutableRegistry, RuntimeError};

pub use limits::WorkerPoolLimits;
pub(super) use messages::PreparedCompletion;
pub use messages::{ActivityCompletion, ActivityWorkItem, SubmitError};

pub const MAX_COMPLETION_WAIT: Duration = Duration::from_millis(25);

#[derive(Clone, Copy)]
pub struct WorkerContext<'a> {
    pub case_root: &'a Path,
    pub request: &'a StructureRequest,
    pub registry: &'a ExecutableRegistry,
    pub owner: &'a RunOwner,
    pub batch: &'a VerificationBatch,
    pub cancel: &'a Arc<AtomicBool>,
    pub resources: &'a super::run_resources::RunResources,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorkerPoolSnapshot {
    pub workers: usize,
    pub outstanding: usize,
    pub running: usize,
    pub peak_running: usize,
}

#[derive(Default)]
struct SharedState {
    stopped: AtomicBool,
    running: AtomicUsize,
    peak_running: AtomicUsize,
}

/// One scoped pool belongs to one run. Connections are created and used only
/// inside workers; the coordinator owns all activity-state writes.
pub struct ActivityWorkerPool<'scope, P: Send + 'scope = ()> {
    context: WorkerContext<'scope>,
    limits: WorkerPoolLimits,
    work: Option<Sender<ActivityWorkItem<P>>>,
    completed: Option<Receiver<ActivityCompletion<P>>>,
    workers: Vec<ScopedJoinHandle<'scope, ()>>,
    outstanding: BTreeSet<String>,
    shared: Arc<SharedState>,
}

impl<'scope, P: Send + 'scope> ActivityWorkerPool<'scope, P> {
    /// `activity_count` bounds the pool to the run's available activities,
    /// independently of how many namespace entries those activities enumerate.
    pub fn start<'env>(
        scope: &'scope Scope<'scope, 'env>,
        context: WorkerContext<'env>,
        activity_count: usize,
    ) -> Result<Self, RuntimeError> {
        let limits = WorkerPoolLimits::for_request(context.request, activity_count)?;
        let (work, receiver) = crossbeam_channel::bounded(limits.capacity());
        let (sender, completed) = crossbeam_channel::bounded(limits.capacity());
        let mut pool = Self {
            context,
            limits,
            work: Some(work),
            completed: Some(completed),
            workers: Vec::with_capacity(limits.workers()),
            outstanding: BTreeSet::new(),
            shared: Arc::new(SharedState::default()),
        };
        for ordinal in 0..limits.workers() {
            let receiver = receiver.clone();
            let sender = sender.clone();
            let shared = pool.shared.clone();
            let worker = std::thread::Builder::new()
                .name(format!("structure-activity-{ordinal}"))
                .spawn_scoped(scope, move || {
                    runner::run(context, receiver, sender, shared);
                })?;
            pool.workers.push(worker);
        }
        Ok(pool)
    }

    pub fn limits(&self) -> WorkerPoolLimits {
        self.limits
    }

    pub(super) fn has_outstanding(&self, matches: impl FnMut(&String) -> bool) -> bool {
        self.outstanding.iter().any(matches)
    }

    pub fn snapshot(&self) -> WorkerPoolSnapshot {
        WorkerPoolSnapshot {
            workers: self.limits.workers(),
            outstanding: self.outstanding.len(),
            running: self.shared.running.load(Ordering::Acquire),
            peak_running: self.shared.peak_running.load(Ordering::Acquire),
        }
    }

    /// Capacity covers queued, executing and completed-but-unconsumed work.
    /// A rejected submission retains the caller's complete item and permit.
    pub fn try_submit(&mut self, item: ActivityWorkItem<P>) -> Result<(), SubmitError<P>> {
        self.reap_finished();
        if self.shared.stopped.load(Ordering::Acquire)
            || self.context.cancel.load(Ordering::Acquire)
        {
            return Err(SubmitError::Stopped(Box::new(item)));
        }
        if let Err(error) = item.validate(self.limits, self.context.registry) {
            return Err(SubmitError::Rejected {
                item: Box::new(item),
                error,
            });
        }
        if self.outstanding.contains(item.key()) {
            return Err(SubmitError::Rejected {
                item: Box::new(item),
                error: RuntimeError::ConflictingWork,
            });
        }
        let Some(sender) = &self.work else {
            return Err(SubmitError::Stopped(Box::new(item)));
        };
        if self.outstanding.len() == self.limits.capacity() {
            return Err(SubmitError::Full(Box::new(item)));
        }
        let key = item.key().to_owned();
        match sender.try_send(item) {
            Ok(()) => {
                self.outstanding.insert(key);
                Ok(())
            }
            Err(TrySendError::Full(item)) => Err(SubmitError::Full(Box::new(item))),
            Err(TrySendError::Disconnected(item)) => {
                let error = self.channel_failure();
                Err(SubmitError::Rejected {
                    item: Box::new(item),
                    error,
                })
            }
        }
    }

    /// Each call waits at most 25 ms; the coordinator retains control of run
    /// cancellation, deadlines and publication between calls.
    pub fn wait(
        &mut self,
        timeout: Duration,
    ) -> Result<Option<ActivityCompletion<P>>, RuntimeError> {
        self.reap_finished();
        if self.outstanding.is_empty() {
            return Ok(None);
        }
        let received = self
            .completed
            .as_ref()
            .expect("worker completion receiver was discarded")
            .recv_timeout(timeout.min(MAX_COMPLETION_WAIT));
        self.reap_finished();
        match received {
            Ok(completion) => {
                if !self.outstanding.remove(&completion.key) {
                    return Err(self.channel_failure());
                }
                if let Some(ready) = completion.ready_to_send_at {
                    tracing::trace!(
                        target: "meow_import_postprocess",
                        stage = "workerCompletionHandoff",
                        wait_ns = u64::try_from(ready.elapsed().as_nanos()).unwrap_or(u64::MAX),
                        outstanding = self.outstanding.len(),
                        "structure worker completion accepted by coordinator"
                    );
                }
                Ok(Some(completion))
            }
            Err(crossbeam_channel::RecvTimeoutError::Timeout) => Ok(None),
            Err(crossbeam_channel::RecvTimeoutError::Disconnected) => Err(self.channel_failure()),
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/structure_runtime_workers.rs"]
mod tests;
