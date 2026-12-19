use super::worker::WorkerOutput;
use super::*;
use crossbeam_channel::{Receiver, RecvTimeoutError, Sender, TryRecvError};
use std::sync::Arc;
use std::time::Duration;

#[allow(clippy::too_many_arguments)]
pub(super) fn coordinate_pipeline<I, T, R, E, C>(
    items: I,
    policy: ExtractionSchedulingPolicy,
    coordinator: &mut C,
    check_cancel: &impl Fn() -> Result<(), E>,
    resource_error: &impl Fn(source_kernel::resources::ResourceError) -> E,
    budget: &Arc<PayloadBudget>,
    estimate_weight: &impl Fn(&I::Item) -> usize,
    task_tx: &Sender<WorkerTask<T>>,
    result_rx: &Receiver<WorkerResult<R>>,
    prepare: &mut impl FnMut(&mut C, I::Item) -> Result<PreparedWork<T, R>, E>,
    apply: &mut impl FnMut(&mut C, R) -> Result<(), E>,
    panic_error: &impl Fn(usize, String) -> Option<E>,
    observe: &mut impl FnMut(SchedulerSnapshot),
) -> Result<(), E>
where
    I: IntoIterator,
    T: Send + RetainedResult,
    R: Send + RetainedResult,
{
    let mut state = CoordinatorState::default();
    for item in items {
        check_cancel()?;
        let estimated_weight = estimate_weight(&item);
        // Sequence credit precedes even Ready/rejected work, so a slow first
        // result cannot accumulate unbounded pending or skipped entries.
        wait_for_input_capacity(
            &mut state,
            policy,
            estimated_weight,
            result_rx,
            coordinator,
            apply,
            panic_error,
            resource_error,
            check_cancel,
            budget,
            observe,
        )?;
        let sequence = state.submitted;
        if reject_oversized(estimated_weight, policy, sequence, panic_error)? {
            state.submitted += 1;
            state.skipped.insert(sequence);
            apply_ready(&mut state, coordinator, apply)?;
            continue;
        }
        // Reserve before preparation; grow nonblocking to actual capacities
        // before the second wait. The lease stays live while awaiting a worker.
        let mut lease = budget.acquire(estimated_weight).map_err(resource_error)?;
        let prepared = prepare(coordinator, item)?;
        check_cancel()?;
        let actual = match &prepared {
            PreparedWork::Ready(output) => output.retained_bytes(),
            PreparedWork::Parallel {
                input,
                weight_bytes,
            } => input.retained_bytes().max(*weight_bytes),
        };
        lease.grow(actual).map_err(resource_error)?;
        state.submitted += 1;
        if !submit_prepared(
            &mut state,
            prepared,
            sequence,
            lease,
            policy,
            task_tx,
            result_rx,
            coordinator,
            apply,
            panic_error,
            resource_error,
            check_cancel,
            budget,
            observe,
        )? {
            break;
        }
        observe(state.snapshot(budget));
    }
    finish_pipeline(
        &mut state,
        result_rx,
        coordinator,
        apply,
        panic_error,
        resource_error,
        check_cancel,
        budget,
        observe,
    )
}

#[allow(clippy::too_many_arguments)]
fn wait_for_input_capacity<R: RetainedResult, E, C>(
    state: &mut CoordinatorState<R>,
    policy: ExtractionSchedulingPolicy,
    estimate: usize,
    result_rx: &Receiver<WorkerResult<R>>,
    coordinator: &mut C,
    apply: &mut impl FnMut(&mut C, R) -> Result<(), E>,
    panic_error: &impl Fn(usize, String) -> Option<E>,
    resource_error: &impl Fn(source_kernel::resources::ResourceError) -> E,
    check_cancel: &impl Fn() -> Result<(), E>,
    budget: &PayloadBudget,
    observe: &mut impl FnMut(SchedulerSnapshot),
) -> Result<(), E> {
    while state.outstanding() >= policy.max_in_flight_items.max(1)
        || (state.in_flight_items > 0
            && budget.current().saturating_add(estimate) > policy.max_in_flight_bytes.max(1))
    {
        receive_completed(
            state,
            result_rx,
            coordinator,
            apply,
            panic_error,
            resource_error,
            check_cancel,
        )?;
        apply_ready(state, coordinator, apply)?;
        observe(state.snapshot(budget));
    }
    Ok(())
}

fn drain_completed<R: RetainedResult, E, C>(
    state: &mut CoordinatorState<R>,
    result_rx: &Receiver<WorkerResult<R>>,
    coordinator: &mut C,
    apply: &mut impl FnMut(&mut C, R) -> Result<(), E>,
    panic_error: &impl Fn(usize, String) -> Option<E>,
    resource_error: &impl Fn(source_kernel::resources::ResourceError) -> E,
) -> Result<(), E> {
    loop {
        match result_rx.try_recv() {
            Ok(result) => record_completed(
                state,
                result,
                coordinator,
                apply,
                panic_error,
                resource_error,
            )?,
            Err(TryRecvError::Empty) => return Ok(()),
            Err(TryRecvError::Disconnected) if state.in_flight_items == 0 => return Ok(()),
            Err(TryRecvError::Disconnected) => return channel_closed(state, panic_error),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn receive_completed<R: RetainedResult, E, C>(
    state: &mut CoordinatorState<R>,
    result_rx: &Receiver<WorkerResult<R>>,
    coordinator: &mut C,
    apply: &mut impl FnMut(&mut C, R) -> Result<(), E>,
    panic_error: &impl Fn(usize, String) -> Option<E>,
    resource_error: &impl Fn(source_kernel::resources::ResourceError) -> E,
    check_cancel: &impl Fn() -> Result<(), E>,
) -> Result<(), E> {
    loop {
        check_cancel()?;
        match result_rx.recv_timeout(Duration::from_millis(25)) {
            Ok(result) => {
                return record_completed(
                    state,
                    result,
                    coordinator,
                    apply,
                    panic_error,
                    resource_error,
                )
            }
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return channel_closed(state, panic_error),
        }
    }
}

pub(super) fn record_completed<R: RetainedResult, E, C>(
    state: &mut CoordinatorState<R>,
    result: WorkerResult<R>,
    coordinator: &mut C,
    apply: &mut impl FnMut(&mut C, R) -> Result<(), E>,
    panic_error: &impl Fn(usize, String) -> Option<E>,
    resource_error: &impl Fn(source_kernel::resources::ResourceError) -> E,
) -> Result<(), E> {
    state.in_flight_items -= 1;
    let WorkerResult {
        sequence,
        output,
        lease,
    } = result;
    match output {
        WorkerOutput::Completed(output) => {
            state.pending.insert(sequence, (output, lease));
        }
        WorkerOutput::Resource(error) => return Err(resource_error(error)),
        WorkerOutput::Panicked(message) => {
            if let Some(error) = panic_error(sequence, message) {
                return Err(error);
            }
            state.skipped.insert(sequence);
        }
    }
    apply_ready(state, coordinator, apply)
}

fn apply_ready<R: RetainedResult, E, C>(
    state: &mut CoordinatorState<R>,
    coordinator: &mut C,
    apply: &mut impl FnMut(&mut C, R) -> Result<(), E>,
) -> Result<(), E> {
    loop {
        if state.skipped.remove(&state.next_apply) {
            state.next_apply += 1;
            continue;
        }
        let Some((mut result, lease)) = state.pending.remove(&state.next_apply) else {
            break;
        };
        let lease = result.retain_lease(lease);
        apply(coordinator, result)?;
        // Apply may consume the result or persist it; its owner is responsible
        // for longer-lived storage allocations. Do not alter durability here.
        drop(lease);
        state.completed += 1;
        state.next_apply += 1;
    }
    Ok(())
}

fn channel_closed<R, E>(
    state: &mut CoordinatorState<R>,
    panic_error: &impl Fn(usize, String) -> Option<E>,
) -> Result<(), E> {
    if let Some(error) = panic_error(state.next_apply, "analysis scheduler channel closed".into()) {
        return Err(error);
    }
    // At most one bounded sequence window, never an input-sized skip set.
    for sequence in state.next_apply..state.submitted {
        if !state.pending.contains_key(&sequence) {
            state.skipped.insert(sequence);
        }
    }
    state.in_flight_items = 0;
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn submit_prepared<T: Send, R: RetainedResult, E, C>(
    state: &mut CoordinatorState<R>,
    prepared: PreparedWork<T, R>,
    sequence: usize,
    lease: PayloadLease,
    policy: ExtractionSchedulingPolicy,
    task_tx: &Sender<WorkerTask<T>>,
    result_rx: &Receiver<WorkerResult<R>>,
    coordinator: &mut C,
    apply: &mut impl FnMut(&mut C, R) -> Result<(), E>,
    panic_error: &impl Fn(usize, String) -> Option<E>,
    resource_error: &impl Fn(source_kernel::resources::ResourceError) -> E,
    check_cancel: &impl Fn() -> Result<(), E>,
    budget: &PayloadBudget,
    observe: &mut impl FnMut(SchedulerSnapshot),
) -> Result<bool, E> {
    match prepared {
        PreparedWork::Ready(output) => {
            state.pending.insert(sequence, (output, lease));
            apply_ready(state, coordinator, apply)?;
        }
        PreparedWork::Parallel { input, .. } => {
            while state.in_flight_items >= policy.worker_count.max(1) {
                receive_completed(
                    state,
                    result_rx,
                    coordinator,
                    apply,
                    panic_error,
                    resource_error,
                    check_cancel,
                )?;
                observe(state.snapshot(budget));
            }
            check_cancel()?;
            if task_tx
                .send(WorkerTask {
                    sequence,
                    input,
                    lease,
                })
                .is_err()
            {
                channel_closed(state, panic_error)?;
                return Ok(false);
            }
            state.in_flight_items += 1;
            drain_completed(
                state,
                result_rx,
                coordinator,
                apply,
                panic_error,
                resource_error,
            )?;
        }
    }
    Ok(true)
}

#[allow(clippy::too_many_arguments)]
fn finish_pipeline<R: RetainedResult, E, C>(
    state: &mut CoordinatorState<R>,
    result_rx: &Receiver<WorkerResult<R>>,
    coordinator: &mut C,
    apply: &mut impl FnMut(&mut C, R) -> Result<(), E>,
    panic_error: &impl Fn(usize, String) -> Option<E>,
    resource_error: &impl Fn(source_kernel::resources::ResourceError) -> E,
    check_cancel: &impl Fn() -> Result<(), E>,
    budget: &PayloadBudget,
    observe: &mut impl FnMut(SchedulerSnapshot),
) -> Result<(), E> {
    while state.in_flight_items > 0 {
        receive_completed(
            state,
            result_rx,
            coordinator,
            apply,
            panic_error,
            resource_error,
            check_cancel,
        )?;
        observe(state.snapshot(budget));
    }
    apply_ready(state, coordinator, apply)?;
    check_cancel()
}
