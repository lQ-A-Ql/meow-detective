use std::sync::{atomic::Ordering, Arc};

use crossbeam_channel::{Receiver, RecvTimeoutError, Sender};
use domain::structure::CancellationScope;
use persistence_sqlite::{CaseReadAccess, CaseReadSession};

use super::super::{ActivityOutput, ExecutionContext, RuntimeError};
use super::{
    ActivityCompletion, ActivityWorkItem, SharedState, WorkerContext, MAX_COMPLETION_WAIT,
};

pub(super) fn run<P: Send>(
    context: WorkerContext<'_>,
    work: Receiver<ActivityWorkItem<P>>,
    completed: Sender<ActivityCompletion<P>>,
    shared: Arc<SharedState>,
) {
    let _exit = WorkerExit {
        context,
        shared: &shared,
    };
    let mut connection = None;
    loop {
        let mut item = match work.recv_timeout(MAX_COMPLETION_WAIT) {
            Ok(item) => item,
            Err(RecvTimeoutError::Timeout) => {
                if shared.stopped.load(Ordering::Acquire) || context.cancel.load(Ordering::Acquire)
                {
                    drop(connection.take());
                }
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        };
        let running = Running::enter(&shared);
        let result =
            if shared.stopped.load(Ordering::Acquire) || context.cancel.load(Ordering::Acquire) {
                Err(RuntimeError::cancelled(CancellationScope::Run))
            } else {
                execute(&context, &mut connection, &mut item)
            };
        drop(item.dispatch_reservation.take());
        if let Some(pool) = &item.resource_pool {
            pool.reduce_reservation_floor(source_kernel::resources::Resources {
                bytes: context.request.resource_policy.page_bytes,
                ..Default::default()
            });
        }
        let preparation = result.as_ref().ok().map(|output| {
            super::preparation::prepare(
                &context,
                &mut item,
                output,
                connection.as_ref().expect("worker connection was opened"),
            )
        });
        drop(running);
        match &result {
            Err(error)
                if !matches!(error, RuntimeError::Target(_))
                    && !super::super::proof_state::is_admission_busy(error) =>
            {
                tracing::error!(
                    work_key = %item.key,
                    adapter = %item.definition.work.adapter_id,
                    operation = %item.definition.work.operation_id,
                    %error,
                    "Structure activity failed"
                );
                shared.stopped.store(true, Ordering::Release);
                context.cancel.store(true, Ordering::Release);
            }
            _ => {}
        }
        if context.cancel.load(Ordering::Acquire) {
            drop(connection.take());
        }
        let completion = ActivityCompletion {
            key: item.key,
            result,
            permit: item.permit,
            ready_to_send_at:
                tracing::enabled!(target: "meow_import_postprocess", tracing::Level::TRACE)
                    .then(std::time::Instant::now),
            preparation,
        };
        if completed.send(completion).is_err() {
            break;
        }
    }
}

fn execute<P>(
    context: &WorkerContext<'_>,
    connection: &mut Option<CaseReadSession>,
    item: &mut ActivityWorkItem<P>,
) -> Result<ActivityOutput, RuntimeError> {
    let _resource_scope = item.resource_pool.as_ref().map_or_else(
        || context.resources.enter(),
        source_kernel::resources::ResourcePool::enter,
    );
    if connection.is_none() {
        *connection = Some(persistence_sqlite::CaseReadSession::open(
            &context.case_root.join("app.db"),
        )?);
    }
    let operation = context
        .registry
        .get(
            &item.definition.work.adapter_id,
            &item.definition.work.operation_id,
        )
        .expect("validated worker operation was removed");
    let cancel = item.cancel.as_ref().unwrap_or(context.cancel);
    if cancel.load(Ordering::Acquire) {
        return Err(RuntimeError::cancelled(CancellationScope::Target));
    }
    let result = if let Some(output) = item.output.take() {
        Ok(output)
    } else {
        operation.execute(
            &item.definition,
            &ExecutionContext {
                connection: connection
                    .as_ref()
                    .expect("worker connection was opened")
                    .read(),
                case_root: context.case_root,
                request: context.request,
                owner: context.owner,
                batch: context.batch,
                input_proofs: &item.input_proofs,
                cancel,
                consumers: &item.consumers,
                resources: context.resources,
            },
        )
    };
    item.consumers.require_completion(
        connection.as_ref().expect("worker connection was opened"),
        &item.definition,
    )?;
    result
}

struct Running<'a>(&'a SharedState);

impl<'a> Running<'a> {
    fn enter(shared: &'a SharedState) -> Self {
        let active = shared.running.fetch_add(1, Ordering::AcqRel) + 1;
        shared.peak_running.fetch_max(active, Ordering::AcqRel);
        Self(shared)
    }
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.0.running.fetch_sub(1, Ordering::AcqRel);
    }
}

struct WorkerExit<'a> {
    context: WorkerContext<'a>,
    shared: &'a SharedState,
}

impl Drop for WorkerExit<'_> {
    fn drop(&mut self) {
        if std::thread::panicking() {
            self.shared.stopped.store(true, Ordering::Release);
            self.context.cancel.store(true, Ordering::Release);
        }
    }
}
