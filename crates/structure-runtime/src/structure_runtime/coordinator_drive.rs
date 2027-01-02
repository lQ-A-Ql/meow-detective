use std::{
    collections::{BTreeSet, VecDeque},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use domain::structure::{ActivityState, CancellationScope, TargetFailure};
use source_kernel::resources::ResourceError;
use source_kernel::resources::Workspace;

use super::{
    coordinator::Coordinator,
    coordinator_work::CompletionStatus,
    workers::{
        ActivityWorkItem, ActivityWorkerPool, SubmitError, WorkerContext, MAX_COMPLETION_WAIT,
    },
    RuntimeError,
};

mod publication_queues;
use publication_queues::PublicationQueues;

enum ReadyDispatch {
    Continue,
    Break,
    Defer,
    DeferBreak,
}

impl Coordinator<'_> {
    pub(super) fn drive(&mut self) -> Result<(), RuntimeError> {
        self.drive_window(true)
    }

    pub(super) fn drive_window(&mut self, settle_inventory: bool) -> Result<(), RuntimeError> {
        self.refresh_target_control()?;
        if self.states.is_empty() && self.start.cancel.load(Ordering::Acquire) {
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
            let mut retained = VecDeque::with_capacity(workers.limits().workers());
            let (mut publications, mut rescanned_publications) =
                (PublicationQueues::default(), BTreeSet::new());
            loop {
                self.refresh_target_control()?;
                let resource_change = resources.pool().changes();
                let resource_version = resource_change.version();
                let mut waiting_for_resources = false;
                let mut advanced = false;
                if self.start.cancel.load(Ordering::Acquire) {
                    workers.stop();
                    self.cancel_active()?;
                    retained.clear();
                    publications.cancel(self);
                } else {
                    (waiting_for_resources, advanced) =
                        self.step_window_tick(&mut workers, &mut retained, &mut publications)?;
                }
                if !advanced
                    && workers.snapshot().outstanding == 0
                    && retained.is_empty()
                    && !self.recovery.is_pending()
                    && publications.len() == 0
                    && (!self.publishing.is_empty()
                        || (!waiting_for_resources
                            && (self.start.cancel.load(Ordering::Acquire)
                                || self.frontier.is_empty())))
                    && self.complete_idle_cycle(&mut rescanned_publications)?
                {
                    if settle_inventory && !self.start.cancel.load(Ordering::Acquire) {
                        if let Some((adapter, operation, anchor)) =
                            self.target_control.window.awaiting_inventory.pop_first()
                        {
                            self.target_control.window.anchor = Some(anchor.clone());
                            self.target_control.window.settling_inventory = true;
                            let bound = self.bind_operation(adapter, operation, anchor, None);
                            self.target_control.window.settling_inventory = false;
                            self.target_control.window.anchor = None;
                            bound?;
                            continue;
                        }
                    }
                    break;
                }
                let mut timeout = if advanced {
                    std::time::Duration::ZERO
                } else {
                    MAX_COMPLETION_WAIT
                };
                for _ in 0..workers.snapshot().outstanding {
                    let Some(completion) = workers.wait(timeout)? else {
                        break;
                    };
                    timeout = std::time::Duration::ZERO;
                    self.refresh_target_control()?;
                    match self.accept_completion(completion)? {
                        CompletionStatus::Finished => {}
                        CompletionStatus::Waiting => waiting_for_resources = true,
                        CompletionStatus::Retry(completion) => retained.push_back(completion),
                        CompletionStatus::Publishing(publication) => {
                            publications.canonical.push_back(publication)
                        }
                    }
                }
                if waiting_for_resources && !advanced && workers.snapshot().outstanding == 0 {
                    resource_change.wait_for_change(resource_version, MAX_COMPLETION_WAIT);
                }
            }
            workers.drain()?;
            Ok(())
        })
    }

    fn step_window_tick(
        &mut self,
        workers: &mut ActivityWorkerPool<'_, Workspace>,
        retained: &mut VecDeque<Box<super::workers::ActivityCompletion<Workspace>>>,
        publications: &mut PublicationQueues,
    ) -> Result<(bool, bool), RuntimeError> {
        let mut waiting_for_resources = self.retry_preparations(workers, retained)?;
        let mut advanced = false;
        self.admit_recovery(
            &mut publications.investigations,
            workers.snapshot().outstanding + retained.len() + publications.canonical.len(),
        )?;
        if !self.recovery.canonical_pending() || !self.target_control.is_retry() {
            self.retire_completed_window()?;
            crate::postprocess_timing::measure("discoverFrontier", || self.discover_frontier())?;
            self.refresh_target_control()?;
            crate::postprocess_timing::measure("registerDemanded", || self.register_demanded())?;
            while let Some(key) = self.readiness.pop_blocked() {
                self.fail(
                    &key,
                    ActivityState::Blocked,
                    TargetFailure::RequiredDependencyFailed,
                )?;
            }
            // Retained output must be prepared before fresh work can pin another page.
            if retained.is_empty() {
                waiting_for_resources |=
                    self.submit_ready(workers, publications.len() + self.recovery.resident())?;
            }
        }
        if publications.len() + self.recovery.resident() > 0 {
            // Queued namespace work may also open and write its checkpoint.
            // Do not start a long archive registration until those writers finish.
            let namespace_writer_outstanding = workers.has_outstanding(|key| {
                self.dag.get(key).is_some_and(|activity| {
                    activity.work.operation_id == "traverse-native-namespace"
                })
            });
            let idle_boundary = workers.snapshot().outstanding == 0 && retained.is_empty();
            advanced = publications.advance(self, namespace_writer_outstanding, idle_boundary)?;
            if advanced {
                self.readiness.record_progress();
            }
            waiting_for_resources |= !advanced;
        }
        Ok((waiting_for_resources, advanced))
    }

    fn retry_preparations(
        &mut self,
        workers: &mut ActivityWorkerPool<'_, Workspace>,
        retained: &mut VecDeque<Box<super::workers::ActivityCompletion<Workspace>>>,
    ) -> Result<bool, RuntimeError> {
        let mut waiting = false;
        for _ in 0..retained.len() {
            let completion = retained.pop_front().expect("retained completion exists");
            if self.states[&completion.key].is_terminal() {
                continue;
            }
            let Some(cancel) = self.admission_cancel(&completion.key)? else {
                continue;
            };
            if workers.snapshot().outstanding >= workers.limits().workers()
                || self.readiness.waiting_on_admission(
                    &completion.key,
                    self.resources.pool().changes().version(),
                )
            {
                if self.expire_admission_if_timed_out(&completion.key)? {
                    continue;
                }
                waiting = true;
                retained.push_back(completion);
                continue;
            }
            let pool = completion.permit.pool();
            let output = completion
                .result
                .as_ref()
                .map_err(|_| RuntimeError::InvalidOutput)?;
            let workspace = match crate::lineage_adapter::worker_resources(
                output,
                self.start.request.resource_policy.page_bytes,
            )?
            .map(|floor| {
                let mut required = floor;
                required.bytes = required.bytes.saturating_add(pool.snapshot().0.bytes);
                self.resources.check_projection_capacity(required)?;
                pool.try_workspace_alongside_live(floor, &cancel)
            })
            .transpose()
            {
                Ok(workspace) => workspace,
                Err(ResourceError::Busy) => {
                    self.defer_admission(&completion.key, "preparation");
                    if self.expire_admission_if_timed_out(&completion.key)? {
                        continue;
                    }
                    waiting = true;
                    retained.push_back(completion);
                    continue;
                }
                Err(error) => {
                    self.fail_operation(
                        &completion.key,
                        super::proof_state::classify(error.into_io()),
                    )?;
                    continue;
                }
            };
            let completion = *completion;
            let definition = self
                .dag
                .get(&completion.key)
                .ok_or(RuntimeError::InvalidDefinition)?
                .clone();
            let consumers = self.target_control.consumers(&completion.key)?;
            let item = ActivityWorkItem::new(
                definition,
                &self.proofs,
                completion.permit,
                workers.limits(),
            )?
            .with_cancel(cancel)
            .with_consumers(consumers)?
            .with_output(completion.result?)
            .with_resource_pool(pool)
            .with_preparation_workspace(workspace);
            workers.try_submit(item).map_err(|error| match error {
                SubmitError::Rejected { error, .. } => error,
                _ => RuntimeError::InvalidOutput,
            })?;
            self.readiness.clear_admission_wait(&completion.key);
        }
        Ok(waiting)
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
        let mut waiting = false;
        let mut deferred = Vec::new();
        for _ in 0..self.readiness.ready_len() {
            if workers.snapshot().outstanding >= workers.limits().workers()
                || workers.snapshot().outstanding + publishing >= workers.limits().capacity()
            {
                break;
            }
            self.refresh_target_control()?;
            let Some(key) = self.readiness.pop_ready() else {
                break;
            };
            match self.try_admit_ready_activity(workers, &key)? {
                ReadyDispatch::Continue => {}
                ReadyDispatch::Break => break,
                ReadyDispatch::Defer => {
                    deferred.push(key);
                    waiting = true;
                }
                ReadyDispatch::DeferBreak => {
                    deferred.push(key);
                    waiting = true;
                    break;
                }
            }
        }
        for key in deferred {
            self.readiness.defer_ready(key);
        }
        Ok(waiting)
    }

    fn try_admit_ready_activity(
        &mut self,
        workers: &mut ActivityWorkerPool<'_, Workspace>,
        key: &str,
    ) -> Result<ReadyDispatch, RuntimeError> {
        if self.states[key].is_terminal() {
            return Ok(ReadyDispatch::Continue);
        }
        if !self.target_control.plan.needs(key) {
            self.fail(
                key,
                ActivityState::Cancelled,
                TargetFailure::Cancelled {
                    scope: CancellationScope::Target,
                },
            )?;
            return Ok(ReadyDispatch::Continue);
        }
        let Some(cancel) = self.admission_cancel(key)? else {
            return Ok(ReadyDispatch::Continue);
        };
        use super::readiness::DispatchDeferral;
        let deferral = if self
            .readiness
            .waiting_on_admission(key, self.resources.pool().changes().version())
        {
            if self.expire_admission_if_timed_out(key)? {
                return Ok(ReadyDispatch::Continue);
            }
            Some(DispatchDeferral::Backoff)
        } else if self.awaiting_publication(key)? {
            Some(DispatchDeferral::Publication)
        } else {
            None
        };
        if let Some(reason) = deferral {
            if matches!(reason, DispatchDeferral::Publication)
                && self.defer_publication_wait(key)?
            {
                return Ok(ReadyDispatch::Continue);
            }
            self.readiness.note_dispatch_deferral(key, reason);
            return Ok(ReadyDispatch::Defer);
        }
        let definition = self.dag.get(key).ok_or(RuntimeError::InvalidDefinition)?;
        let operation = self
            .start
            .registry
            .get(&definition.work.adapter_id, &definition.work.operation_id)
            .ok_or(RuntimeError::InvalidDefinition)?;
        let Some(reservation) = operation.try_reserve_dispatch(definition)? else {
            if self.defer_publication_wait(key)? {
                return Ok(ReadyDispatch::Continue);
            }
            self.readiness
                .note_dispatch_deferral(key, DispatchDeferral::Publication);
            return Ok(ReadyDispatch::Defer);
        };
        self.readiness.clear_publication_wait(key);
        let floor = operation.dispatch_floor();
        let permit = match self.reserve_execution(floor, &cancel) {
            Ok(permit) => permit,
            Err(ResourceError::Busy) => {
                self.defer_admission(key, "execution");
                if self.expire_admission_if_timed_out(key)? {
                    return Ok(ReadyDispatch::Continue);
                }
                self.readiness
                    .note_dispatch_deferral(key, DispatchDeferral::Resources);
                // This operation's floor can exceed another ready operation's.
                return Ok(if floor != source_kernel::resources::Resources::default() {
                    ReadyDispatch::Defer
                } else {
                    ReadyDispatch::DeferBreak
                });
            }
            Err(error) => {
                self.fail_operation(key, super::proof_state::classify(error.into_io()))?;
                return Ok(ReadyDispatch::Continue);
            }
        };
        Ok(
            if self.submit_activity_item(workers, key, permit, cancel, reservation)? {
                ReadyDispatch::Continue
            } else {
                ReadyDispatch::Break
            },
        )
    }

    fn submit_activity_item(
        &mut self,
        workers: &mut ActivityWorkerPool<'_, Workspace>,
        key: &str,
        permit: Workspace,
        cancel: Arc<AtomicBool>,
        reservation: Box<dyn Send>,
    ) -> Result<bool, RuntimeError> {
        let pool = permit.pool();
        let definition = match crate::postprocess_timing::measure("startActivity", || {
            self.prepare_activity(key)
        }) {
            Ok(definition) => definition,
            Err(error) => {
                self.fail_operation(key, error)?;
                return Ok(true);
            }
        };
        let item = ActivityWorkItem::new(definition, &self.proofs, permit, workers.limits())?
            .with_resource_pool(pool)
            .with_cancel(cancel)
            .with_dispatch_reservation(reservation)
            .with_consumers(self.target_control.consumers(key)?)?;
        match workers.try_submit(item) {
            Ok(()) => {
                self.readiness.finish_dispatch_wait(
                    key,
                    &self
                        .dag
                        .get(key)
                        .expect("dispatched activity exists")
                        .work
                        .operation_id,
                );
                Ok(true)
            }
            Err(SubmitError::Stopped(item)) if self.start.cancel.load(Ordering::Acquire) => {
                let _item = item;
                self.fail(
                    key,
                    ActivityState::Cancelled,
                    TargetFailure::Cancelled {
                        scope: CancellationScope::Run,
                    },
                )?;
                Ok(false)
            }
            Err(SubmitError::Rejected { error, .. }) => Err(error),
            Err(SubmitError::Full(_) | SubmitError::Stopped(_)) => Err(RuntimeError::InvalidOutput),
        }
    }

    fn defer_publication_wait(&mut self, key: &str) -> Result<bool, RuntimeError> {
        self.readiness.note_publication_wait(key);
        if !self.readiness.publication_wait_expired(key) {
            return Ok(false);
        }
        self.readiness.log_publication_wait_timeout(key);
        self.fail_operation(key, RuntimeError::Target(TargetFailure::DeadlineExceeded))?;
        Ok(true)
    }

    fn awaiting_publication(&self, key: &str) -> Result<bool, RuntimeError> {
        let definition = self.dag.get(key).ok_or(RuntimeError::InvalidDefinition)?;
        Ok(definition.work.input_capability_versions.iter().any(|id| {
            self.target_control
                .consumers
                .producers
                .get(id)
                .is_some_and(|producer| self.publishing.contains(producer))
        }))
    }
}

#[cfg(test)]
#[path = "../../tests/unit/structure_runtime_coordinator_drive.rs"]
mod tests;
