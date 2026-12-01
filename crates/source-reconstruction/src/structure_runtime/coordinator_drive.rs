use std::sync::atomic::Ordering;

use domain::structure::{ActivityState, CancellationScope, TargetFailure};

use super::{
    coordinator::Coordinator,
    workers::{
        ActivityWorkItem, ActivityWorkerPool, SubmitError, WorkerContext, MAX_COMPLETION_WAIT,
    },
    RuntimeError,
};

impl Coordinator<'_> {
    pub(super) fn drive(&mut self) -> Result<(), RuntimeError> {
        if self.states.is_empty() {
            self.discover_frontier()?;
        }
        let batch = self.batch.clone();
        let context = WorkerContext {
            case_root: self.start.case_root,
            request: self.start.request,
            registry: self.start.registry,
            attempt_id: self.start.attempt_id,
            owner_id: self.start.owner_id,
            batch: &batch,
            cancel: self.start.cancel,
        };
        std::thread::scope(|scope| {
            let mut workers = ActivityWorkerPool::start(
                scope,
                context,
                self.start.request.resource_policy.active_work_items as usize,
            )?;
            loop {
                if self.start.cancel.load(Ordering::Acquire) {
                    workers.stop();
                    self.cancel_active()?;
                } else {
                    self.discover_frontier()?;
                    while let Some(key) = self.readiness.pop_blocked() {
                        self.fail(
                            &key,
                            ActivityState::Blocked,
                            TargetFailure::RequiredDependencyFailed,
                        )?;
                    }
                    self.submit_ready(&mut workers)?;
                }
                if workers.snapshot().outstanding == 0 {
                    break;
                }
                if let Some(completion) = workers.wait(MAX_COMPLETION_WAIT)? {
                    self.accept_completion(completion)?;
                }
            }
            workers.drain()?;
            Ok(())
        })
    }

    fn discover_frontier(&mut self) -> Result<(), RuntimeError> {
        while let Some(id) = self.frontier.pop() {
            self.discover(&id)?;
        }
        Ok(())
    }

    fn submit_ready(&mut self, workers: &mut ActivityWorkerPool<'_>) -> Result<(), RuntimeError> {
        while workers.snapshot().outstanding < workers.limits().workers() {
            let Some(key) = self.readiness.pop_ready() else {
                break;
            };
            let definition = self.prepare_activity(&key)?;
            let item = ActivityWorkItem::new(definition, &self.proofs, (), workers.limits())?;
            match workers.try_submit(item) {
                Ok(()) => {}
                Err(SubmitError::Stopped(_)) if self.start.cancel.load(Ordering::Acquire) => {
                    self.fail(
                        &key,
                        ActivityState::Cancelled,
                        TargetFailure::Cancelled {
                            scope: CancellationScope::Run,
                        },
                    )?;
                    break;
                }
                Err(SubmitError::Rejected { error, .. }) => return Err(error),
                Err(SubmitError::Full(_) | SubmitError::Stopped(_)) => {
                    return Err(RuntimeError::InvalidOutput)
                }
            }
        }
        Ok(())
    }
}
