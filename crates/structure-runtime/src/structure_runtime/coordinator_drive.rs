use std::{collections::VecDeque, sync::atomic::Ordering};

use domain::structure::{ActivityState, CancellationScope, TargetFailure};
use source_kernel::resource_budget::{ResourceError, Workspace};

use super::{
    coordinator::Coordinator,
    coordinator_work::CompletionStatus,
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
            owner: self.start.owner,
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
            let mut retained: VecDeque<Box<super::workers::ActivityCompletion<Workspace>>> =
                VecDeque::with_capacity(workers.limits().workers());
            let mut publications = VecDeque::with_capacity(workers.limits().workers());
            loop {
                self.refresh_target_control()?;
                let mut waiting_for_resources = false;
                if self.start.cancel.load(Ordering::Acquire) {
                    workers.stop();
                    self.cancel_active()?;
                    retained.clear();
                } else {
                    self.retry_preparations(&mut workers, &mut retained)?;
                    if publications.is_empty() {
                        self.retire_completed_window()?;
                    }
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
                    waiting_for_resources |= self.submit_ready(&mut workers, publications.len())?;
                }
                if let Some(publication) = publications.pop_front() {
                    let mut publication = Some(publication);
                    self.advance_publication(&mut publication)?;
                    if let Some(publication) = publication {
                        publications.push_back(publication);
                    }
                }
                if workers.snapshot().outstanding == 0
                    && retained.is_empty()
                    && publications.is_empty()
                    && !waiting_for_resources
                    && (self.start.cancel.load(Ordering::Acquire) || self.frontier.is_empty())
                {
                    break;
                }
                let timeout = if publications.is_empty() {
                    MAX_COMPLETION_WAIT
                } else {
                    std::time::Duration::ZERO
                };
                if let Some(completion) = workers.wait(timeout)? {
                    self.refresh_target_control()?;
                    match self.accept_completion(completion)? {
                        CompletionStatus::Finished => {}
                        CompletionStatus::Waiting => waiting_for_resources = true,
                        CompletionStatus::Retry(completion) => retained.push_back(completion),
                        CompletionStatus::Publishing(publication) => {
                            publications.push_back(publication)
                        }
                    }
                }
                if waiting_for_resources && workers.snapshot().outstanding == 0 {
                    std::thread::park_timeout(MAX_COMPLETION_WAIT);
                }
            }
            workers.drain()?;
            Ok(())
        })
    }

    fn retry_preparations(
        &mut self,
        workers: &mut ActivityWorkerPool<'_, Workspace>,
        retained: &mut VecDeque<Box<super::workers::ActivityCompletion<Workspace>>>,
    ) -> Result<(), RuntimeError> {
        for _ in 0..retained.len() {
            let completion = *retained.pop_front().expect("retained completion exists");
            let definition = self
                .dag
                .get(&completion.key)
                .ok_or(RuntimeError::InvalidDefinition)?
                .clone();
            let cancel = self.target_control.token(&self.dag, &completion.key)?;
            let consumers = self.target_control.consumers(&completion.key)?;
            let pool = completion.permit.pool();
            let item = ActivityWorkItem::new(
                definition,
                &self.proofs,
                completion.permit,
                workers.limits(),
            )?
            .with_cancel(cancel)
            .with_consumers(consumers)?
            .with_output(completion.result?)
            .with_resource_pool(pool);
            workers.try_submit(item).map_err(|error| match error {
                SubmitError::Rejected { error, .. } => error,
                _ => RuntimeError::InvalidOutput,
            })?;
        }
        Ok(())
    }

    pub(super) fn discover_frontier(&mut self) -> Result<(), RuntimeError> {
        for _ in 0..self.frontier.len() {
            let Some(id) = self.frontier.pop() else {
                break;
            };
            self.discover(&id)?;
        }
        Ok(())
    }

    fn submit_ready(
        &mut self,
        workers: &mut ActivityWorkerPool<'_, Workspace>,
        publishing: usize,
    ) -> Result<bool, RuntimeError> {
        while workers.snapshot().outstanding < workers.limits().workers()
            && workers.snapshot().outstanding + publishing < workers.limits().capacity()
        {
            self.refresh_target_control()?;
            let Some(key) = self.readiness.pop_ready() else {
                break;
            };
            if self.states[&key].is_terminal() {
                continue;
            }
            if !self.target_control.plan.needs(&key) {
                self.fail(
                    &key,
                    ActivityState::Cancelled,
                    TargetFailure::Cancelled {
                        scope: CancellationScope::Target,
                    },
                )?;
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
            let pool = permit.pool();
            let definition = self.prepare_activity(&key)?;
            let item = ActivityWorkItem::new(definition, &self.proofs, permit, workers.limits())?
                .with_resource_pool(pool)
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
