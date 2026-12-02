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
        mut output: ActivityOutput,
    ) -> Result<(), RuntimeError> {
        require_owner(&self.start, &output)?;
        output.validate(definition).map_err(|error| match error {
            RuntimeError::Io(error) => proof_state::classify(error),
            error => error,
        })?;
        self.validate_inputs(definition, &output)?;
        if let Some(native) = &output.native {
            native.validate_stored(
                self.start.connection,
                self.start.case_root,
                self.start.cancel,
            )?;
        }
        if let Some(analysis) = &output.analysis {
            let stored = persistence_source::analysis_results::read_analysis_result(
                self.start.case_root,
                &analysis.source_revision,
                &analysis.receipt.id,
            )?;
            if stored.receipt != analysis.receipt
                || stored.reference != analysis.storage
                || stored.output != analysis.details
            {
                return Err(RuntimeError::InvalidOutput);
            }
        }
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
        let inputs = definition
            .work
            .input_capability_versions
            .iter()
            .filter_map(|id| self.proofs.get(id).cloned())
            .collect::<Vec<_>>();
        let checkpoint = super::stored_output::prepare(&self.start, &output)?;
        let lineage = super::lineage_completion::prepare(&self.start, definition, &output)?;
        commit_success(
            &self.start,
            &self.target_control,
            &self.dag,
            key,
            expected,
            &mut output,
            &inputs,
            checkpoint.as_ref(),
            lineage.as_ref(),
        )?;
        super::lineage_completion::drain(&self.start, lineage)?;
        self.publish_output(key, output, roles)
    }

    pub(super) fn publish_output(
        &mut self,
        key: &str,
        output: ActivityOutput,
        roles: usize,
    ) -> Result<(), RuntimeError> {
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
        if let Some(native) = output.native {
            let capture = native.source_capture();
            let id = domain::structure::canonical_identity("source-capture-v1", capture)?;
            self.authorized_captures.insert(id, capture.clone());
            self.native_results.insert(key.into(), native);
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

    pub(super) fn prepare_capabilities(
        &self,
        entries: &[CapabilityEntry],
    ) -> Result<usize, RuntimeError> {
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
    {
        return Err(RuntimeError::InvalidOutput);
    }
    Ok(())
}

impl Coordinator<'_> {
    pub(super) fn validate_inputs(
        &self,
        definition: &ActivityDefinition,
        output: &ActivityOutput,
    ) -> Result<(), RuntimeError> {
        let Some(native) = &output.native else {
            if !self
                .authorized_captures
                .values()
                .any(|capture| &capture.source == output.proof.source_revision())
            {
                return Err(RuntimeError::InvalidOutput);
            }
            if definition.work.adapter_id == super::goal_requirements::input_adapter::ADAPTER {
                return super::goal_requirements::input_adapter::validate_inputs(
                    definition,
                    output
                        .analysis
                        .as_ref()
                        .ok_or(RuntimeError::InvalidOutput)?,
                    &self.capabilities,
                );
            }
            if output.analysis.is_some() && definition.subject.source().is_some() {
                let inputs = definition
                    .work
                    .input_capability_versions
                    .iter()
                    .map(|id| self.capabilities.get(id))
                    .collect::<Result<Vec<_>, _>>()?;
                for entry in &output.capabilities {
                    if !inputs.iter().flatten().any(|input| {
                        input.capability.view_id == entry.capability.view_id
                            && input.capability.coverage == entry.capability.coverage
                    }) {
                        return Err(RuntimeError::InvalidOutput);
                    }
                }
            }
            return Ok(());
        };
        if let super::NativeActivityResult::Namespace(result) = native {
            let id = domain::structure::canonical_identity("source-capture-v1", &result.capture)?;
            return if self.authorized_captures.get(&id) == Some(&result.capture) {
                Ok(())
            } else {
                Err(RuntimeError::InvalidOutput)
            };
        }
        let subject = definition
            .subject
            .source()
            .ok_or(RuntimeError::InvalidOutput)?;
        let id = definition
            .subject
            .identity()
            .map_err(|_| RuntimeError::InvalidOutput)?;
        if self.authorized_captures.get(&id) != Some(subject) {
            return Err(RuntimeError::InvalidOutput);
        }
        let parents: &[super::native_discovery::NativeInputBinding] = match native {
            super::NativeActivityResult::Catalog(_)
            | super::NativeActivityResult::PublishedCatalog(_) => return Ok(()),
            super::NativeActivityResult::Observation(result) => &result.inputs,
            super::NativeActivityResult::Derived(result) => &result.parents,
            super::NativeActivityResult::Ceph(result) => result.inputs(),
            super::NativeActivityResult::UnlockedCatalog(result) => {
                std::slice::from_ref(&result.input)
            }
            super::NativeActivityResult::Namespace(_) => unreachable!("namespace was authorized"),
        };
        for parent in parents {
            let id = domain::structure::canonical_identity("source-capture-v1", &parent.capture)?;
            if self.authorized_captures.get(&id) != Some(&parent.capture)
                || self
                    .capabilities
                    .get(&parent.capability.id)?
                    .map(|entry| &entry.capability)
                    != Some(&parent.capability)
                || !definition
                    .work
                    .input_capability_versions
                    .contains(&parent.capability.id)
            {
                return Err(RuntimeError::InvalidOutput);
            }
        }
        Ok(())
    }
}

#[allow(clippy::too_many_arguments)]
fn commit_success(
    start: &RuntimeStart<'_>,
    control: &super::target_control::RuntimeTargetControl,
    dag: &super::ActivityDag,
    key: &str,
    expected: ActivityState,
    output: &mut ActivityOutput,
    inputs: &[std::sync::Arc<super::ActivityProof>],
    checkpoint: Option<&persistence_sqlite::repositories::structure_run_repo::RunCheckpoint>,
    lineage: Option<&crate::evidence_lineage::PreparedLineage>,
) -> Result<(), RuntimeError> {
    let _inputs = inputs
        .iter()
        .map(|proof| proof.fence_connection(start.connection))
        .collect::<Vec<_>>();
    let _fence = output.proof.fence_connection(start.connection);
    let transaction = Transaction::new_unchecked(start.connection, TransactionBehavior::Immediate)
        .map_err(persistence_sqlite::DbError::from)?;
    require_owner(start, output)?;
    for input in inputs {
        input.validate().map_err(proof_state::classify)?;
    }
    output.proof.validate().map_err(proof_state::classify)?;
    SourceRevisionRepo::new(&transaction).require_current(output.proof.source_revision())?;
    let owner = super::persistence::owner(start)?;
    control.guard_publication(
        &transaction,
        &owner,
        start.request,
        dag,
        key,
        &mut output.target_results,
    )?;
    let checkpoint = checkpoint
        .map(|checkpoint| {
            super::stored_output::with_target_results(checkpoint, &output.target_results)
        })
        .transpose()?;
    super::receipt_storage::persist(&transaction, &owner, &output.proof)?;
    if let Some(checkpoint) = &checkpoint {
        StructureRunRepo::new(&transaction)
            .save_checkpoint_in_transaction(&owner, key, checkpoint)?;
    }
    super::lineage_completion::save_checkpoint(start, &transaction, key, lineage)?;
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
    super::lineage_completion::stage(
        start,
        &transaction,
        dag.get(key).ok_or(RuntimeError::InvalidDefinition)?,
        output,
        lineage,
    )?;
    if let Some(analysis) = &output.analysis {
        analysis.publish_processing(&transaction)?;
    }
    require_owner(start, output)?;
    output.proof.validate().map_err(proof_state::classify)?;
    if let Err(error) = transaction.commit() {
        output.proof.validate().map_err(proof_state::classify)?;
        return Err(persistence_sqlite::DbError::from(error).into());
    }
    Ok(())
}
