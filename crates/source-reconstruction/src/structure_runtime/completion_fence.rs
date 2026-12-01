use std::collections::BTreeMap;

use domain::structure::{ActivityState, ResourceKind, TargetFailure, TargetStatus};
use persistence_sqlite::repositories::{
    source_revision_repo::SourceRevisionRepo,
    structure_run_repo::{RunActivityUpdate, StructureRunRepo},
};
use rusqlite::{Transaction, TransactionBehavior};

use super::{
    coordinator::Coordinator, frontier::CapabilityEntry, proof_state, ActivityDefinition,
    ActivityOutput, RuntimeError, RuntimeStart,
};

impl Coordinator<'_> {
    pub(super) fn complete(
        &mut self,
        key: &str,
        definition: &ActivityDefinition,
        output: ActivityOutput,
    ) -> Result<(), RuntimeError> {
        require_owner(&self.start, &output)?;
        output.validate(definition).map_err(|error| match error {
            RuntimeError::Io(error) => proof_state::classify(error),
            error => error,
        })?;
        require_owner(&self.start, &output)?;
        for result in &output.target_results {
            if self.results.get(&result.target_id).is_some_and(|existing| {
                existing != result && existing.status != TargetStatus::NeedsEvidence
            }) {
                return Err(RuntimeError::InvalidOutput);
            }
        }
        let roles = self.prepare_capabilities(&output.capabilities)?;
        let expected = *self
            .states
            .get(key)
            .ok_or(RuntimeError::InvalidDefinition)?;
        commit_success(&self.start, key, expected, &output)?;
        let ids = self
            .capabilities
            .publish_batch_to_frontier(output.capabilities, &mut self.frontier)
            .expect("validated capability publication changed during exclusive completion");
        self.capability_roles = roles;
        self.states.insert(key.into(), ActivityState::Succeeded);
        self.readiness.completed(key, ActivityState::Succeeded);
        for id in ids {
            self.proofs.insert(id, output.proof.clone());
        }
        if let Some(analysis) = output.analysis {
            self.analysis_results.insert(key.into(), analysis);
        }
        if let Some(plan) = output.read_plan {
            self.read_plans.insert(key.into(), plan);
        }
        for result in output.target_results {
            self.results.insert(result.target_id.clone(), result);
        }
        self.proofs.insert(key.into(), output.proof);
        Ok(())
    }

    fn prepare_capabilities(&self, entries: &[CapabilityEntry]) -> Result<usize, RuntimeError> {
        let mut added = BTreeMap::<&str, &CapabilityEntry>::new();
        for entry in entries {
            entry.validate()?;
            if let Some(existing) = self.capabilities.get(&entry.capability.id)? {
                if existing != entry {
                    return Err(super::frontier::FrontierError::CapabilityConflict.into());
                }
                continue;
            }
            if let Some(existing) = added.insert(&entry.capability.id, entry) {
                if existing != entry {
                    return Err(super::frontier::FrontierError::CapabilityConflict.into());
                }
            }
        }
        let limit = self.start.request.resource_policy.active_work_items as usize;
        require_capacity(self.capabilities.len(), added.len(), limit)?;
        require_capacity(self.frontier.len(), added.len(), limit)?;
        let mut roles = self.capability_roles;
        for entry in added.into_values() {
            roles = require_capacity(roles, entry.native_roles.len(), limit * 8)?;
        }
        Ok(roles)
    }
}

fn require_capacity(used: usize, additional: usize, limit: usize) -> Result<usize, RuntimeError> {
    let required = used.checked_add(additional).ok_or(RuntimeError::Capacity)?;
    if required > limit {
        return Err(RuntimeError::Target(TargetFailure::ResourceLimit {
            resource: ResourceKind::ActiveWork,
            required: required as u64,
            limit: limit as u64,
        }));
    }
    Ok(required)
}

fn require_owner(start: &RuntimeStart<'_>, output: &ActivityOutput) -> Result<(), RuntimeError> {
    if output.proof.attempt().attempt_id != start.attempt_id
        || output.proof.attempt().owner != start.owner_id
        || output.proof.source_revision().case_id != start.request.case_id
        || !start
            .request
            .source_scope
            .iter()
            .any(|capture| &capture.source == output.proof.source_revision())
    {
        return Err(RuntimeError::InvalidOutput);
    }
    Ok(())
}

fn commit_success(
    start: &RuntimeStart<'_>,
    key: &str,
    expected: ActivityState,
    output: &ActivityOutput,
) -> Result<(), RuntimeError> {
    let _fence = output.proof.fence_connection(start.connection);
    let transaction = Transaction::new_unchecked(start.connection, TransactionBehavior::Immediate)
        .map_err(persistence_sqlite::DbError::from)?;
    require_owner(start, output)?;
    output.proof.validate().map_err(proof_state::classify)?;
    SourceRevisionRepo::new(&transaction).require_current(output.proof.source_revision())?;
    let owner = super::persistence::owner(start)?;
    super::receipt_storage::persist(&transaction, &owner, &output.proof)?;
    StructureRunRepo::new(&transaction).transition_activity_in_transaction(
        &owner,
        RunActivityUpdate {
            work_key: key,
            expected,
            next: ActivityState::Succeeded,
            receipt: Some(output.proof.id()),
            failure: None,
        },
    )?;
    require_owner(start, output)?;
    output.proof.validate().map_err(proof_state::classify)?;
    if let Err(error) = transaction.commit() {
        output.proof.validate().map_err(proof_state::classify)?;
        return Err(persistence_sqlite::DbError::from(error).into());
    }
    Ok(())
}
