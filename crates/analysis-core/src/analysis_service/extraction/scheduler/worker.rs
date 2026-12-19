use super::{
    catch_unwind, panic_message, AssertUnwindSafe, AtomicBool, Ordering, PayloadLease,
    RetainedResult,
};
use crossbeam_channel::{Receiver, Sender};
use source_kernel::resources::ResourceError;

pub(super) struct WorkerTask<T> {
    pub(super) sequence: usize,
    pub(super) input: T,
    pub(super) lease: PayloadLease,
}

pub(super) struct WorkerResult<R> {
    pub(super) sequence: usize,
    pub(super) output: WorkerOutput<R>,
    pub(super) lease: PayloadLease,
}

pub(super) enum WorkerOutput<R> {
    Completed(R),
    Panicked(String),
    Resource(ResourceError),
}

pub(super) fn worker_loop<T, R>(
    task_rx: Receiver<WorkerTask<T>>,
    result_tx: Sender<WorkerResult<R>>,
    stop: &AtomicBool,
    work: &(impl Fn(T) -> R + Sync),
) where
    T: Send,
    R: Send + RetainedResult,
{
    while !stop.load(Ordering::Acquire) {
        let Ok(task) = task_rx.recv() else {
            break;
        };
        if stop.load(Ordering::Acquire) {
            break;
        }
        let WorkerTask {
            sequence,
            input,
            mut lease,
        } = task;
        let output = match catch_unwind(AssertUnwindSafe(|| {
            let output = work(input);
            match lease.grow(output.retained_bytes()) {
                Ok(()) => WorkerOutput::Completed(output),
                Err(error) => WorkerOutput::Resource(error),
            }
        })) {
            Ok(output) => output,
            Err(payload) => WorkerOutput::Panicked(panic_message(payload)),
        };
        // The coordinator drops its receiver before join on every exit path.
        if result_tx
            .send(WorkerResult {
                sequence,
                output,
                lease,
            })
            .is_err()
        {
            break;
        }
    }
}
