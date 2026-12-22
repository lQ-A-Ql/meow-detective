use crossbeam_channel::bounded;
use std::panic::{catch_unwind, resume_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, Ordering};

mod gate;
mod input_budget;
mod lease;
mod pipeline;
mod recovery;
mod state;
mod worker;
pub(crate) use gate::source_extraction_gate;
use input_budget::reject_oversized;
pub(super) use lease::PayloadAdmissionError;
use lease::PayloadBudget;
pub(super) use lease::PayloadLease;
use pipeline::coordinate_pipeline;
pub(super) use recovery::retry_payload_contention;
use state::CoordinatorState;
use worker::{worker_loop, WorkerResult, WorkerTask};

const DEFAULT_MAX_IN_FLIGHT_BYTES: usize = 256 * 1024 * 1024;
const THROTTLED_MAX_IN_FLIGHT_BYTES: usize = 128 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct ExtractionSchedulingPolicy {
    pub(super) worker_count: usize,
    /// Covers every submitted sequence, including Ready and skipped results.
    pub(super) max_in_flight_items: usize,
    pub(super) max_in_flight_bytes: usize,
}

impl ExtractionSchedulingPolicy {
    pub(super) fn for_current_process(max_workers: Option<usize>) -> Self {
        Self::for_runtime(
            source_kernel::resources::resolve_analysis_worker_count(max_workers),
            source_kernel::resources::current_rss_mb(),
            source_kernel::resources::default_memory_soft_limit_mb(),
        )
    }

    fn for_runtime(worker_count: usize, rss_mb: u64, memory_soft_limit_mb: u64) -> Self {
        let worker_count = source_kernel::resources::resolve_analysis_worker_count_for_memory(
            Some(worker_count),
            rss_mb,
            memory_soft_limit_mb,
        );
        Self {
            worker_count,
            max_in_flight_items: worker_count,
            max_in_flight_bytes: if rss_mb > 0 && rss_mb >= memory_soft_limit_mb {
                THROTTLED_MAX_IN_FLIGHT_BYTES
            } else {
                DEFAULT_MAX_IN_FLIGHT_BYTES
            },
        }
    }
}

pub(super) enum PreparedWork<T, R> {
    Ready(R),
    Parallel { input: T, weight_bytes: usize },
}

/// Actual owned container capacities; excludes allocations owned by readers,
/// caches or the persistent output engine, which retain their own accounting.
pub(super) trait RetainedResult {
    fn retained_bytes(&self) -> usize;

    /// Most inputs report their buffers directly. Deferred inputs override
    /// this when the read/capture estimate covers a distinct allocation.
    fn scheduling_bytes(&self, estimated_buffer_bytes: usize) -> usize {
        self.retained_bytes().max(estimated_buffer_bytes)
    }

    /// Consumers retaining payloads beyond apply transfer the existing lease,
    /// rather than acquiring the same allocation from the root a second time.
    fn retain_lease(&mut self, lease: PayloadLease) -> Option<PayloadLease> {
        Some(lease)
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct SchedulerSnapshot {
    pub(super) submitted: usize,
    pub(super) completed: usize,
    pub(super) in_flight_items: usize,
    pub(super) in_flight_bytes: usize,
    pub(super) pending_items: usize,
    pub(super) outstanding_items: usize,
    pub(super) retained_bytes: usize,
}

// Hooks remain explicit: coordinator-only preparation/application, worker
// execution, cancellation, visible admission failure, and panic degradation.
#[allow(clippy::too_many_arguments)]
pub(super) fn run_bounded_ordered<I, T, R, E, C>(
    items: I,
    policy: ExtractionSchedulingPolicy,
    coordinator: &mut C,
    check_cancel: impl Fn() -> Result<(), E>,
    resource_error: impl Fn(PayloadAdmissionError) -> E,
    estimate_weight: impl Fn(&I::Item) -> usize,
    mut prepare: impl FnMut(&mut C, I::Item) -> Result<PreparedWork<T, R>, E>,
    work: impl Fn(T) -> R + Sync,
    mut apply: impl FnMut(&mut C, R) -> Result<(), E>,
    panic_error: impl Fn(usize, String) -> Option<E> + Sync,
    mut observe: impl FnMut(SchedulerSnapshot),
) -> Result<(), E>
where
    I: IntoIterator,
    T: Send + RetainedResult,
    R: Send + RetainedResult,
{
    let queue_bound = policy.max_in_flight_items.max(1);
    let worker_count = policy.worker_count.max(1).min(queue_bound);
    let stop = AtomicBool::new(false);
    let run_budget = source_kernel::resources::current_pool();
    // Charge bounded channel storage and ordering nodes before channel
    // allocation; payload leases cover only their owned buffers afterwards.
    let _bookkeeping = run_budget
        .try_acquire(
            source_kernel::resources::Resources {
                bytes: bookkeeping_bytes::<T, R>(policy) as u64,
                ..source_kernel::resources::Resources::default()
            },
            None,
        )
        .map_err(|error| resource_error(error.into()))?;
    let payload_budget = PayloadBudget::new(run_budget.clone(), policy.max_in_flight_bytes);
    std::thread::scope(|scope| {
        let (task_tx, task_rx) = bounded::<WorkerTask<T>>(queue_bound);
        let (result_tx, result_rx) = bounded::<WorkerResult<R>>(queue_bound);
        let mut workers = Vec::with_capacity(worker_count);
        for _ in 0..worker_count {
            let receiver = task_rx.clone();
            let sender = result_tx.clone();
            let work_ref = &work;
            let stop_ref = &stop;
            let worker_budget = run_budget.clone();
            workers.push(scope.spawn(move || {
                let _budget = worker_budget.enter();
                worker_loop(receiver, sender, stop_ref, work_ref)
            }));
        }
        drop(task_rx);
        drop(result_tx);
        // Coordinator callbacks may panic too. Close both channel ends before
        // joining, including unwind paths, so full-channel senders can exit.
        let result = catch_unwind(AssertUnwindSafe(|| {
            coordinate_pipeline(
                items,
                policy,
                coordinator,
                &check_cancel,
                &resource_error,
                &payload_budget,
                &estimate_weight,
                &task_tx,
                &result_rx,
                &mut prepare,
                &mut apply,
                &panic_error,
                &mut observe,
            )
        }));
        stop.store(true, Ordering::Release);
        drop(task_tx);
        drop(result_rx);
        let worker_panic = join_workers(workers, &panic_error);
        match result {
            Err(payload) => resume_unwind(payload),
            Ok(Err(error)) => Err(error),
            Ok(Ok(())) => worker_panic.map_or(Ok(()), Err),
        }
    })
}

fn join_workers<E>(
    workers: Vec<std::thread::ScopedJoinHandle<'_, ()>>,
    panic_error: &impl Fn(usize, String) -> Option<E>,
) -> Option<E> {
    let mut error = None;
    for (id, worker) in workers.into_iter().enumerate() {
        if worker.join().is_err() && error.is_none() {
            error = panic_error(
                id,
                "analysis scheduler worker terminated unexpectedly".into(),
            );
        }
    }
    error
}
fn bookkeeping_bytes<T, R>(policy: ExtractionSchedulingPolicy) -> usize {
    let slots = policy.max_in_flight_items.max(1);
    // Queue slots include channel sequence tags. Tree nodes, thread join
    // entries and lease vectors use a bounded conservative allocator envelope.
    slots
        .saturating_mul(
            std::mem::size_of::<WorkerTask<T>>()
                .saturating_add(std::mem::size_of::<WorkerResult<R>>())
                .saturating_add(512),
        )
        .saturating_add(policy.worker_count.max(1).min(slots).saturating_mul(256))
}

fn panic_message(payload: Box<dyn std::any::Any + Send>) -> String {
    let message = if let Some(message) = payload.downcast_ref::<&str>() {
        *message
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.as_str()
    } else {
        "analysis parser panicked without a string payload"
    };
    // Panic diagnostics must not become an unbounded retained result.
    message.chars().take(128).collect()
}

#[cfg(test)]
#[path = "../../../tests/unit/analysis_service/extraction/scheduler.rs"]
mod tests;
