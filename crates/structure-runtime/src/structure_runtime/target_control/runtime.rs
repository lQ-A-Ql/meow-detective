use std::{
    collections::{BTreeMap, BTreeSet},
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{RunOwner, StructureRequest, StructureSubmission, TargetFailure};
use persistence_sqlite::repositories::structure_run_control_repo::{
    RunAttemptSelection, RunControlScope, StructureRunControlRepo,
};
use rusqlite::Connection;

use super::{
    super::{ActivityDag, RuntimeError},
    ActivityCancellation, DemandPlan, PersistedTargetControl, TargetConsumers,
};

pub(in crate::structure_runtime) struct RuntimeTargetControl {
    owner: RunOwner,
    pub(super) consumers: TargetConsumers,
    pub(in crate::structure_runtime) plan: DemandPlan,
    pub(super) activities: ActivityCancellation,
    pub(super) resolved: RunAttemptSelection,
    retry: bool,
    pub(in crate::structure_runtime) submission: domain::structure::StructureSubmission,
    pub(super) input_aliases: BTreeMap<String, String>,
    pub(in crate::structure_runtime) unavailable: BTreeMap<String, TargetFailure>,
    pub(in crate::structure_runtime) binding_failures: BTreeMap<String, TargetFailure>,
}

impl RuntimeTargetControl {
    pub(in crate::structure_runtime) fn new(
        connection: &Connection,
        owner: &RunOwner,
        request: &StructureRequest,
        submission: &StructureSubmission,
    ) -> Result<Self, RuntimeError> {
        let control = PersistedTargetControl::load(connection, owner)?;
        let mut consumers = TargetConsumers::new(request)?;
        let resolved = match StructureRunControlRepo::new(connection)
            .attempt_selection(owner)
            .map_err(super::TargetControlError::from)?
        {
            Some(selection) => selection,
            None => super::prepare_attempt_selection(connection, owner, submission)?,
        };
        if !consumers.explicit {
            for root in &resolved.target_ids {
                consumers.admit_result(root)?;
            }
        }
        let input_aliases = StructureRunControlRepo::new(connection)
            .bootstrap_aliases(owner)
            .map_err(super::TargetControlError::from)?;
        for (input, source) in &input_aliases {
            if !consumers.explicit {
                consumers.admit_result(source)?;
                consumers.bind_input(input, source)?;
            }
        }
        Ok(Self {
            owner: owner.clone(),
            consumers,
            resolved,
            retry: control.retry_from.is_some(),
            submission: submission.clone(),
            input_aliases,
            plan: DemandPlan::default(),
            activities: ActivityCancellation::default(),
            unavailable: BTreeMap::new(),
            binding_failures: BTreeMap::new(),
        })
    }

    pub(in crate::structure_runtime) fn demand(
        &self,
        control: &PersistedTargetControl,
        request: &StructureRequest,
        dag: &ActivityDag,
    ) -> Result<DemandPlan, RuntimeError> {
        let selected = if self.retry {
            self.consumers.resolve(Some(&RunControlScope::Targets {
                target_ids: self.resolved.target_ids.clone(),
            }))?
        } else {
            self.consumers.resolve(None)?
        };
        let cancelled = match control.cancellation.as_ref() {
            Some(scope) => self.consumers.resolve(Some(scope))?,
            None => BTreeSet::new(),
        };
        let cancelled = selected.intersection(&cancelled).cloned().collect();
        let active = selected.difference(&cancelled).cloned().collect();
        Ok(DemandPlan::build(
            request,
            dag,
            &self.consumers,
            active,
            cancelled,
        )?)
    }

    pub(in crate::structure_runtime) fn token(
        &mut self,
        dag: &ActivityDag,
        key: &str,
    ) -> Result<Arc<AtomicBool>, RuntimeError> {
        Ok(self.activities.token(dag, &self.plan, key)?)
    }

    pub(in crate::structure_runtime) fn cancel_run(&self) {
        self.activities.cancel_run();
    }

    pub(in crate::structure_runtime) fn completed(&mut self, key: &str) {
        self.activities.completed(key);
    }

    pub(in crate::structure_runtime) fn consumers(
        &self,
        key: &str,
    ) -> Result<super::ActivityConsumers, RuntimeError> {
        super::ActivityConsumers::from_demand(key, &self.plan, &self.consumers, &self.owner)
    }

    pub(in crate::structure_runtime) fn record_unavailable(
        &mut self,
        key: &str,
        failure: TargetFailure,
    ) {
        self.unavailable.insert(key.into(), failure);
    }

    pub(in crate::structure_runtime) fn unavailable_dependency(
        &self,
        dag: &ActivityDag,
        key: &str,
    ) -> Result<Option<TargetFailure>, RuntimeError> {
        let dependencies = super::demand::dependencies(dag, &self.consumers, key)?;
        let ancestors = super::demand::closure(dag, &self.consumers, dependencies)?;
        Ok(ancestors
            .iter()
            .any(|key| self.unavailable.contains_key(key))
            .then_some(TargetFailure::RequiredDependencyFailed))
    }

    pub(super) fn record_selection(
        &mut self,
        connection: &Connection,
        owner: &RunOwner,
        work_keys: impl IntoIterator<Item = String>,
    ) -> Result<(), RuntimeError> {
        let count = self.resolved.work_keys.len();
        self.resolved.work_keys.extend(work_keys);
        let repository = StructureRunControlRepo::new(connection);
        if self.resolved.work_keys.len() != count
            || repository
                .attempt_selection(owner)
                .map_err(super::TargetControlError::from)?
                .is_none()
        {
            repository
                .record_attempt_selection(owner, &self.resolved)
                .map_err(super::TargetControlError::from)?;
        }
        Ok(())
    }
}
