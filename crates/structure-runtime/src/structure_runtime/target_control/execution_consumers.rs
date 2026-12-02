use std::collections::{BTreeMap, BTreeSet};

use domain::structure::{CancellationScope, RunOwner, TargetFailure};
use persistence_sqlite::repositories::structure_run_control_repo::{
    RunControlScope, StructureRunControlRepo,
};
use rusqlite::Connection;

use super::{
    super::{ActivityDefinition, RuntimeError},
    DemandPlan, TargetConsumers, TargetControlError,
};

/// Immutable demand provenance carried with one existing work item.
#[derive(Clone)]
pub struct ActivityConsumers {
    work_key: String,
    target_ids: BTreeSet<String>,
    aliases: BTreeMap<String, BTreeSet<String>>,
    owner: Option<RunOwner>,
}

impl ActivityConsumers {
    /// A direct operation consumes its actual subject. Runtime dispatch supplies the DAG consumers.
    pub fn direct(definition: &ActivityDefinition) -> Result<Self, RuntimeError> {
        Ok(Self {
            work_key: definition.key()?,
            target_ids: BTreeSet::from([definition
                .subject
                .identity()
                .map_err(|_| RuntimeError::InvalidDefinition)?]),
            aliases: BTreeMap::new(),
            owner: None,
        })
    }

    pub(in crate::structure_runtime) fn from_demand(
        key: &str,
        plan: &DemandPlan,
        consumers: &TargetConsumers,
        owner: &RunOwner,
    ) -> Result<Self, RuntimeError> {
        let ids = plan
            .work_consumers
            .get(key)
            .filter(|ids| !ids.is_empty())
            .ok_or(RuntimeError::InvalidDefinition)?;
        Ok(Self {
            work_key: key.into(),
            target_ids: ids.clone(),
            aliases: consumers.aliases.clone(),
            owner: Some(owner.clone()),
        })
    }

    pub fn target_ids(&self) -> &BTreeSet<String> {
        &self.target_ids
    }

    pub(in crate::structure_runtime) fn require_completion(
        &self,
        connection: &Connection,
        definition: &ActivityDefinition,
    ) -> Result<(), RuntimeError> {
        if let Some(owner) = &self.owner {
            self.require_active(connection, owner, definition)?;
        }
        Ok(())
    }

    pub(in crate::structure_runtime) fn validate_work(
        &self,
        definition: &ActivityDefinition,
    ) -> Result<(), RuntimeError> {
        if self.work_key != definition.key()? || self.target_ids.is_empty() {
            return Err(RuntimeError::InvalidDefinition);
        }
        Ok(())
    }

    /// This uses the caller's transaction when invoked by a native publication callback.
    pub(in crate::structure_runtime) fn require_active(
        &self,
        connection: &Connection,
        owner: &RunOwner,
        definition: &ActivityDefinition,
    ) -> Result<(), RuntimeError> {
        self.validate_work(definition)?;
        if self
            .owner
            .as_ref()
            .is_some_and(|expected| expected != owner)
        {
            return Err(RuntimeError::LostOwner);
        }
        let repository = StructureRunControlRepo::new(connection);
        let control = repository
            .snapshot(owner)
            .map_err(TargetControlError::from)?;
        if matches!(control.cancellation, Some(RunControlScope::Run)) {
            return Err(cancelled(CancellationScope::Run));
        }
        let mut aliases = self.aliases.clone();
        for (input, source) in repository
            .bootstrap_aliases(owner)
            .map_err(TargetControlError::from)?
        {
            aliases.entry(input).or_default().insert(source);
        }
        let selected = self.resolve(control.selection.as_ref(), &aliases)?;
        let cancelled_ids = match control.cancellation.as_ref() {
            Some(scope) => self.resolve(Some(scope), &aliases)?,
            None => BTreeSet::new(),
        };
        if self
            .target_ids
            .intersection(&selected)
            .all(|id| cancelled_ids.contains(id))
        {
            return Err(cancelled(CancellationScope::Target));
        }
        Ok(())
    }

    fn resolve(
        &self,
        scope: Option<&RunControlScope>,
        aliases: &BTreeMap<String, BTreeSet<String>>,
    ) -> Result<BTreeSet<String>, RuntimeError> {
        let Some(RunControlScope::Targets { target_ids }) = scope else {
            return Ok(self.target_ids.clone());
        };
        let mut resolved = BTreeSet::new();
        let mut pending = target_ids.iter().cloned().collect::<Vec<_>>();
        while let Some(id) = pending.pop() {
            if resolved.insert(id.clone()) {
                if resolved.len() > 8192 {
                    return Err(RuntimeError::Capacity);
                }
                pending.extend(aliases.get(&id).into_iter().flatten().cloned());
            }
        }
        Ok(resolved)
    }
}

fn cancelled(scope: CancellationScope) -> RuntimeError {
    RuntimeError::Target(TargetFailure::Cancelled { scope })
}
