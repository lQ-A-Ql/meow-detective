use std::sync::atomic::Ordering;

use domain::structure::{ActivityState, CancellationScope, TargetFailure};
use source_kernel::resource_budget::{ResourceError, ResourcePermit};

use super::{
    coordinator::Coordinator,
    workers::{
        ActivityWorkItem, ActivityWorkerPool, SubmitError, WorkerContext, MAX_COMPLETION_WAIT,
    },
    RuntimeError,
};

impl Coordinator<'_> {
    pub(super) fn drive(&mut self) -> Result<(), RuntimeError> {
        self.refresh_target_control()?;
        if self.states.is_empty() {
            self.discover_frontier()?;
        }
        let batch = self.batch.clone();
        let resources = self.resources.clone();
        let context = WorkerContext {
            case_root: self.start.case_root,
            request: self.start.request,
            registry: self.start.registry,
            attempt_id: self.start.attempt_id,
            owner_id: self.start.owner_id,
            batch: &batch,
            cancel: self.start.cancel,
            resources: &resources,
        };
        std::thread::scope(|scope| {
            let mut workers = ActivityWorkerPool::start(
                scope,
                context,
                self.start.request.resource_policy.active_work_items as usize,
            )?;
            loop {
                self.refresh_target_control()?;
                let mut waiting_for_resources = false;
                if self.start.cancel.load(Ordering::Acquire) {
                    workers.stop();
                    self.cancel_active()?;
                } else {
                    self.discover_frontier()?;
                    self.refresh_target_control()?;
                    self.register_demanded()?;
                    while let Some(key) = self.readiness.pop_blocked() {
                        self.fail(
                            &key,
                            ActivityState::Blocked,
                            TargetFailure::RequiredDependencyFailed,
                        )?;
                    }
                    waiting_for_resources = self.submit_ready(&mut workers)?;
                }
                if workers.snapshot().outstanding == 0 {
                    if waiting_for_resources {
                        std::thread::park_timeout(MAX_COMPLETION_WAIT);
                        continue;
                    }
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

    fn submit_ready(
        &mut self,
        workers: &mut ActivityWorkerPool<'_, ResourcePermit>,
    ) -> Result<bool, RuntimeError> {
        while workers.snapshot().outstanding < workers.limits().workers() {
            self.refresh_target_control()?;
            let Some(key) = self.readiness.pop_ready() else {
                break;
            };
            if !self.target_control.plan.needs(&key) || self.states[&key].is_terminal() {
                continue;
            }
            let cancel = self.target_control.token(&self.dag, &key)?;
            if let Err(error) = source_kernel::source_runtime::range_view::check_active(
                &cancel,
                self.start.request.resource_policy.deadline_unix_ms,
            ) {
                self.fail_operation(&key, super::proof_state::classify(error))?;
                continue;
            }
            let permit = match self.resources.try_activity(&cancel) {
                Ok(permit) => permit,
                Err(ResourceError::Busy) => {
                    self.readiness.defer_ready(key);
                    return Ok(true);
                }
                Err(error) => {
                    self.fail_operation(&key, super::proof_state::classify(error.into_io()))?;
                    continue;
                }
            };
            let definition = self.prepare_activity(&key)?;
            let item = ActivityWorkItem::new(definition, &self.proofs, permit, workers.limits())?
                .with_cancel(cancel)
                .with_consumers(self.target_control.consumers(&key)?)?;
            match workers.try_submit(item) {
                Ok(()) => {}
                Err(SubmitError::Stopped(item)) if self.start.cancel.load(Ordering::Acquire) => {
                    let _item = item;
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
        Ok(false)
    }
}
