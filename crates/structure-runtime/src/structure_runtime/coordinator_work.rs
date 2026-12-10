use std::sync::atomic::Ordering;

use domain::structure::{ActivityState, CancellationScope, TargetFailure};
use source_kernel::resource_budget::Workspace;

use super::{
    coordinator::Coordinator, workers::ActivityCompletion, ActivityDefinition, RuntimeError,
};

impl Coordinator<'_> {
    pub(super) fn restore_persisted(&mut self) -> Result<(), RuntimeError> {
        let start = super::RuntimeStart {
            connection: self.start.connection,
            case_root: self.start.case_root,
            request: self.start.request,
            submission: self.start.submission,
            registry: self.start.registry,
            owner: self.start.owner,
            cancel: self.start.cancel,
        };
        super::persistence::visit_persisted_activities(&start, |page| {
            for stored in page {
                if self.dag.node_count() >= self.window_limit() / 2 {
                    if self.states.values().all(|state| state.is_terminal()) {
                        self.discover_frontier()?;
                    }
                    if self.states.values().any(|state| !state.is_terminal()) {
                        self.drive()?;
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
        workers_idle: bool,
    ) -> Result<(bool, Option<ActivityCompletion<Workspace>>), RuntimeError> {
        let ActivityCompletion {
            key,
            result,
            permit,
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
            return Ok((false, None));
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
            if let Err(error) = source_kernel::source_runtime::range_view::check_active(
                &cancel,
                self.start.request.resource_policy.deadline_unix_ms,
            ) {
                self.fail_operation(&key, super::proof_state::classify(error))?;
                return Ok((false, None));
            }
            self.readiness.defer_ready(key);
            return Ok((true, None));
        } else {
            match result {
                Ok(output) => {
                    let definition = self
                        .dag
                        .get(&key)
                        .expect("completed activity is absent")
                        .clone();
                    match self.complete(&key, &definition, output, &permit, workers_idle) {
                        Ok(Some(output)) => {
                            return Ok((
                                true,
                                Some(ActivityCompletion {
                                    key,
                                    result: Ok(output),
                                    permit,
                                }),
                            ));
                        }
                        outcome => outcome.map(|_| self.target_control.completed(&key)),
                    }
                }
                Err(error) => Err(error),
            }
        };
        match outcome {
            Ok(()) => Ok((false, None)),
            Err(error) => self.fail_operation(&key, error).map(|()| (false, None)),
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
}
