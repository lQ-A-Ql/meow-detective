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
    pub(super) fn reserve_execution(
        &self,
        floor: source_kernel::resources::Resources,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<Workspace, source_kernel::resources::ResourceError> {
        let mut required = floor;
        required.bytes = required
            .bytes
            .saturating_add(self.start.request.resource_policy.page_bytes);
        self.resources.check_projection_capacity(required)?;
        self.resources.try_activity_with_floor(floor, cancel)
    }

    pub(super) fn admission_cancel(
        &mut self,
        key: &str,
    ) -> Result<Option<std::sync::Arc<std::sync::atomic::AtomicBool>>, RuntimeError> {
        let cancel = self.target_control.token(&self.dag, key)?;
        if let Err(error) = source_kernel::source_runtime::check_active(
            &cancel,
            self.start.request.resource_policy.deadline_unix_ms,
        ) {
            let error = super::proof_state::classify(error);
            if matches!(error, RuntimeError::Target(TargetFailure::DeadlineExceeded)) {
                self.readiness.log_admission_timeout(key);
            }
            self.fail_operation(key, error)?;
            return Ok(None);
        }
        Ok(Some(cancel))
    }

    pub(super) fn expire_admission_if_timed_out(
        &mut self,
        key: &str,
    ) -> Result<bool, RuntimeError> {
        if !self.readiness.admission_expired(key) {
            return Ok(false);
        }
        self.readiness.log_admission_timeout(key);
        self.fail_operation(key, RuntimeError::Target(TargetFailure::DeadlineExceeded))?;
        Ok(true)
    }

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
        let activity = self.dag.get(key).ok_or(RuntimeError::InvalidDefinition)?;
        if matches!(
            activity.work.goal_id.as_str(),
            "native-storage-discovery" | "native-ceph-reconstruction"
        ) {
            let output = match &activity.subject {
                domain::structure::ActivitySubject::InputSet { revision }
                    if activity.stage == domain::structure::StructureStage::AtomicPublication =>
                {
                    Some((activity.work.version_witness_blake3.as_str(), revision))
                }
                _ => None,
            };
            persistence_sqlite::repositories::StructureRunRepo::new(&*self.start.connection)
                .admit_discovery(self.start.owner, output)
                .map_err(super::native_catalog::catalog_database_error)?;
        }
        let state = self
            .states
            .get_mut(key)
            .ok_or(RuntimeError::InvalidDefinition)?;
        match *state {
            ActivityState::Pending | ActivityState::Ready | ActivityState::Admitted => {
                persistence_sqlite::repositories::StructureRunRepo::new(&*self.start.connection)
                    .start_activity(self.start.owner, key, *state)?;
                *state = ActivityState::Running;
            }
            ActivityState::Running => {}
            _ => return Err(RuntimeError::InvalidDefinition),
        }
        Ok(activity.clone())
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
            self.defer_admission(&key, "execution");
            self.readiness.defer_ready(key);
            return Ok(CompletionStatus::Waiting);
        } else {
            match result {
                Ok(output) => {
                    let definition = self
                        .dag
                        .get(&key)
                        .expect("completed activity is absent")
                        .clone();
                    match preparation.ok_or(RuntimeError::InvalidOutput)? {
                        Err(error) if super::proof_state::is_admission_busy(&error) => {
                            self.defer_admission(&key, "preparation");
                            return Ok(CompletionStatus::Retry(Box::new(ActivityCompletion {
                                key,
                                result: Ok(output),
                                permit,
                                preparation: None,
                                ready_to_send_at: None,
                            })));
                        }
                        Err(error) => Err(error),
                        Ok(prepared) => {
                            match self.complete(&key, &definition, output, permit, prepared) {
                                Ok(publication) => {
                                    self.readiness.record_progress();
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
        let status = match outcome {
            Ok(()) => Ok(CompletionStatus::Finished),
            Err(error) => self
                .fail_operation(&key, error)
                .map(|()| CompletionStatus::Finished),
        };
        if status.is_ok() {
            self.readiness.record_progress();
        }
        status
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

    pub(super) fn defer_admission(&mut self, key: &str, stage: &'static str) {
        let version = self.resources.pool().changes().version();
        self.readiness.defer_admission(key, stage, version);
        tracing::debug!(
            work_key = %key,
            stage,
            resource_version = version,
            "Activity waiting for resource admission"
        );
    }
}
