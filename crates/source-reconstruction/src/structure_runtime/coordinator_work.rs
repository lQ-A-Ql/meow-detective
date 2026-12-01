use std::sync::atomic::Ordering;

use domain::structure::{ActivityState, CancellationScope, TargetFailure};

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
        completion: ActivityCompletion,
    ) -> Result<(), RuntimeError> {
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
        } else {
            result.and_then(|output| self.complete(key, &definition, output))
        };
        match outcome {
            Ok(()) => Ok(()),
            Err(RuntimeError::Target(failure)) => {
                let state = match failure {
                    TargetFailure::Cancelled { .. } => ActivityState::Cancelled,
                    TargetFailure::MissingCapabilities { .. }
                    | TargetFailure::MissingEvidence { .. }
                    | TargetFailure::RequiredDependencyFailed => ActivityState::Blocked,
                    _ => ActivityState::Failed,
                };
                self.fail(key, state, failure)
            }
            Err(error) => Err(error),
        }
    }
}
