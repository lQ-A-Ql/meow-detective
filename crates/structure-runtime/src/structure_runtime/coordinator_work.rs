use std::sync::atomic::Ordering;

use domain::structure::{ActivityState, CancellationScope, TargetFailure};
use source_kernel::resources::Workspace;

use super::{
    completion_fence::PendingPublication, coordinator::Coordinator, workers::ActivityCompletion,
    ActivityDefinition, RuntimeError,
};

pub(super) enum CompletionStatus {
    Finished,
    Waiting,
    Retry(Box<ActivityCompletion<Workspace>>),
    Publishing(Box<PendingPublication>),
}

impl<'case> Coordinator<'case> {
    pub(super) fn restore_persisted(&mut self) -> Result<(), RuntimeError> {
        let connection =
            persistence_sqlite::CaseReadSession::open(&self.start.case_root.join("app.db"))?;
        let owner = self.start.owner;
        let policy = &self.start.request.resource_policy;
        super::persistence::visit_persisted_activities(&connection, owner, policy, |page| {
            for stored in page {
                if self.dag.node_count() >= self.window_limit() / 2 {
                    if self.states.values().all(|state| state.is_terminal()) {
                        self.discover_frontier()?;
                    }
                    if self.states.values().any(|state| !state.is_terminal()) {
                        // More persisted inventories may exist on the next page.
                        self.drive_window(false)?;
                    }
                    self.retire_completed_window()?;
                }
                self.restore_record(stored, &mut Default::default())?;
            }
            Ok(())
        })
    }

    pub(super) fn prepare_activity(
        &mut self,
        key: &str,
    ) -> Result<ActivityDefinition, RuntimeError> {
        match self.states[key] {
            ActivityState::Pending => {
                self.transition(key, ActivityState::Ready, None, None)?;
                self.transition(key, ActivityState::Admitted, None, None)?;
                self.transition(key, ActivityState::Running, None, None)?;
            }
            ActivityState::Ready => {
                self.transition(key, ActivityState::Admitted, None, None)?;
                self.transition(key, ActivityState::Running, None, None)?;
            }
            ActivityState::Admitted => {
                self.transition(key, ActivityState::Running, None, None)?;
            }
            ActivityState::Running => {}
            _ => return Err(RuntimeError::InvalidDefinition),
        }
        Ok(self.dag.get(key).expect("ready activity is absent").clone())
    }

    pub(super) fn accept_completion(
        &mut self,
        completion: ActivityCompletion<Workspace>,
    ) -> Result<CompletionStatus, RuntimeError> {
        let ActivityCompletion {
            key,
            result,
            permit,
            preparation,
            ready_to_send_at: _,
        } = completion;
        let result = match result {
            Err(error)
                if !matches!(error, RuntimeError::Target(_))
                    && !super::proof_state::is_admission_busy(&error) =>
            {
                return Err(error)
            }
            result => result,
        };
        if self.states[&key].is_terminal() {
            return Ok(CompletionStatus::Finished);
        }
        let outcome = if self.start.cancel.load(Ordering::Acquire) {
            Err(RuntimeError::cancelled(CancellationScope::Run))
        } else if !self.target_control.plan.needs(&key) {
            Err(RuntimeError::cancelled(CancellationScope::Target))
        } else if result
            .as_ref()
            .is_err_and(super::proof_state::is_admission_busy)
        {
            drop(permit);
            let cancel = self.target_control.token(&self.dag, &key)?;
            if let Err(error) = source_kernel::source_runtime::check_active(
                &cancel,
                self.start.request.resource_policy.deadline_unix_ms,
            ) {
                self.fail_operation(&key, super::proof_state::classify(error))?;
                return Ok(CompletionStatus::Finished);
            }
            if self.readiness.back_off_admission(&key) {
                self.readiness.defer_ready(key);
                return Ok(CompletionStatus::Waiting);
            }
            Err(self.backoff_exhausted(&key, "execution"))
        } else {
            match result {
                Ok(output) => {
                    let definition = self
                        .dag
                        .get(&key)
                        .expect("completed activity is absent")
                        .clone();
                    match preparation.ok_or(RuntimeError::InvalidOutput)? {
                        Err(error)
                            if super::proof_state::is_admission_busy(&error)
                                && self.readiness.back_off_admission(&key) =>
                        {
                            return Ok(CompletionStatus::Retry(Box::new(ActivityCompletion {
                                key,
                                result: Ok(output),
                                permit,
                                preparation: None,
                                ready_to_send_at: None,
                            })));
                        }
                        Err(error) if super::proof_state::is_admission_busy(&error) => {
                            Err(self.backoff_exhausted(&key, "preparation"))
                        }
                        Err(error) => Err(error),
                        Ok(prepared) => {
                            match self.complete(&key, &definition, output, permit, prepared) {
                                Ok(publication) => {
                                    return Ok(CompletionStatus::Publishing(publication));
                                }
                                Err(error) => Err(error),
                            }
                        }
                    }
                }
                Err(error) => Err(error),
            }
        };
        match outcome {
            Ok(()) => Ok(CompletionStatus::Finished),
            Err(error) => self
                .fail_operation(&key, error)
                .map(|()| CompletionStatus::Finished),
        }
    }

    pub(super) fn fail_operation(
        &mut self,
        key: &str,
        error: RuntimeError,
    ) -> Result<(), RuntimeError> {
        let RuntimeError::Target(mut failure) = error else {
            return Err(error);
        };
        if matches!(failure, TargetFailure::Cancelled { .. })
            && self.start.cancel.load(Ordering::Acquire)
        {
            failure = TargetFailure::Cancelled {
                scope: CancellationScope::Run,
            };
        }
        let state = match failure {
            TargetFailure::Cancelled { .. } => ActivityState::Cancelled,
            TargetFailure::MissingCapabilities { .. }
            | TargetFailure::MissingEvidence { .. }
            | TargetFailure::RequiredDependencyFailed => ActivityState::Blocked,
            _ => ActivityState::Failed,
        };
        self.fail(key, state, failure)
    }

    fn backoff_exhausted(&self, key: &str, stage: &'static str) -> RuntimeError {
        log_backoff_exhausted(key, self.readiness.admission_retry_count(key), stage)
    }
}

pub(super) fn log_backoff_exhausted(key: &str, attempts: u32, stage: &'static str) -> RuntimeError {
    tracing::warn!(
        work_key = %key,
        attempts,
        stage,
        reason = "admission_backoff_exhausted",
        "Activity resource admission backoff exhausted; failing as IoUnavailable"
    );
    RuntimeError::Target(TargetFailure::IoUnavailable)
}
