use std::sync::atomic::Ordering;

use domain::structure::{ActivityState, CancellationScope, TargetFailure};
use source_kernel::resource_budget::ResourcePermit;

use super::{
    coordinator::Coordinator, workers::ActivityCompletion, ActivityDefinition, RuntimeError,
};

impl Coordinator<'_> {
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
        completion: ActivityCompletion<ResourcePermit>,
    ) -> Result<(), RuntimeError> {
        let _permit = completion.permit;
        self.refresh_target_control()?;
        let key = &completion.key;
        let result = match completion.result {
            Err(error) if !matches!(error, RuntimeError::Target(_)) => return Err(error),
            result => result,
        };
        if self.states[key].is_terminal() {
            return Ok(());
        }
        let definition = self
            .dag
            .get(key)
            .expect("completed activity is absent")
            .clone();
        let outcome = if self.start.cancel.load(Ordering::Acquire) {
            Err(RuntimeError::Target(TargetFailure::Cancelled {
                scope: CancellationScope::Run,
            }))
        } else if !self.target_control.plan.needs(key) {
            Err(RuntimeError::Target(TargetFailure::Cancelled {
                scope: CancellationScope::Target,
            }))
        } else {
            result.and_then(|output| {
                let capabilities = output.capabilities.clone();
                self.complete(key, &definition, output)?;
                self.target_control.completed(key);
                self.record_control_capabilities(key, &capabilities)
            })
        };
        match outcome {
            Ok(()) => Ok(()),
            Err(error) => self.fail_operation(key, error),
        }
    }

    pub(super) fn fail_operation(
        &mut self,
        key: &str,
        error: RuntimeError,
    ) -> Result<(), RuntimeError> {
        let RuntimeError::Target(failure) = error else {
            return Err(error);
        };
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
