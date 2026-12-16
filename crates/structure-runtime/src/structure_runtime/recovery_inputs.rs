use std::collections::BTreeSet;

use persistence_sqlite::repositories::RunActivity;
use persistence_sqlite::repositories::StructureRunRepo;

use super::{coordinator::Coordinator, ActivityDefinition, RuntimeError};

impl Coordinator<'_> {
    pub(super) fn restore_record(
        &mut self,
        stored: RunActivity,
        visiting: &mut BTreeSet<String>,
    ) -> Result<(), RuntimeError> {
        match stored.registration.definition.get("kind") {
            None => {}
            Some(serde_json::Value::String(kind)) if kind == "source_bootstrap" => return Ok(()),
            Some(_) => return Err(RuntimeError::InvalidDefinition),
        }
        let definition: ActivityDefinition = serde_json::from_value(stored.registration.definition)
            .map_err(|_| RuntimeError::InvalidDefinition)?;
        let activity = stored.registration.activity;
        if activity.case_id != self.start.request.case_id
            || activity.run_id != self.activity_run_id
            || activity.attempt_id != self.start.owner.attempt_id
            || activity.owner_id != self.start.owner.owner_id
            || definition.key()? != activity.work_key
            || definition.definition_digest()? != activity.definition_sha256
            || definition.work.input_capability_versions != activity.input_capability_ids
            || definition.dependencies != stored.registration.dependencies
        {
            return Err(RuntimeError::InvalidDefinition);
        }
        if let Some(existing) = self.dag.get(&activity.work_key) {
            return if existing == &definition {
                Ok(())
            } else {
                Err(RuntimeError::ConflictingWork)
            };
        }
        if !visiting.insert(activity.work_key.clone()) {
            return Err(RuntimeError::DependencyCycle);
        }
        let owner = self.start.owner;
        for dependency in &definition.dependencies {
            if self.dag.get(dependency).is_none() {
                let parent = {
                    let repository = StructureRunRepo::new(&*self.start.connection);
                    let parent = repository
                        .get_activity(&owner.key, &owner.attempt_id, dependency)?
                        .ok_or(RuntimeError::MissingDependency)?;
                    (!parent.registration.activity.state.is_terminal()
                        || repository.activity_lineage_pending(owner, dependency)?)
                    .then_some(parent)
                };
                if let Some(parent) = parent {
                    self.restore_record(parent, visiting)?;
                }
            }
        }
        for id in &definition.work.input_capability_versions {
            if self.capabilities.get(id)?.is_some() {
                continue;
            }
            let parent = {
                let repository = StructureRunRepo::new(&*self.start.connection);
                if let Some(producer) =
                    repository.capability_producer(&owner.key, &owner.attempt_id, id)?
                {
                    if self.dag.get(&producer.work_key).is_none()
                        && repository.activity_lineage_pending(owner, &producer.work_key)?
                    {
                        Some(
                            repository
                                .get_activity(&owner.key, &owner.attempt_id, &producer.work_key)?
                                .ok_or(RuntimeError::MissingDependency)?,
                        )
                    } else {
                        None
                    }
                } else {
                    None
                }
            };
            if let Some(parent) = parent {
                self.restore_record(parent, visiting)?;
            }
        }
        visiting.remove(&activity.work_key);
        self.insert(vec![definition])
    }

    pub(super) fn restore_input(&mut self, id: &str) -> Result<(), RuntimeError> {
        let owner = self.start.owner;
        let repository = StructureRunRepo::new(&*self.start.connection);
        let producer = repository
            .capability_producer(&owner.key, &owner.attempt_id, id)?
            .ok_or(RuntimeError::InvalidOutput)?;
        let stored = repository
            .get_activity(&owner.key, &owner.attempt_id, &producer.work_key)?
            .ok_or(RuntimeError::MissingDependency)?;
        let activity = stored.registration.activity;
        let definition: ActivityDefinition = serde_json::from_value(stored.registration.definition)
            .map_err(|_| RuntimeError::InvalidDefinition)?;
        if activity.state != domain::structure::ActivityState::Succeeded
            || activity.attempt_id != owner.attempt_id
            || activity.owner_id != owner.owner_id
            || activity.output_receipt.as_deref() != Some(producer.checkpoint_id.as_str())
            || definition.key()? != activity.work_key
            || definition.definition_digest()? != activity.definition_sha256
            || definition.scope_id != self.scope_id
        {
            return Err(RuntimeError::InvalidDefinition);
        }
        let checkpoint = repository
            .get_checkpoint(
                &owner.key,
                &owner.attempt_id,
                &producer.work_key,
                &producer.checkpoint_id,
            )?
            .ok_or(RuntimeError::InvalidOutput)?;
        let stored: super::stored_output::StoredOutput =
            serde_json::from_value(checkpoint.payload)?;
        let entry: super::frontier::CapabilityEntry = serde_json::from_value(producer.capability)?;
        if !stored.capabilities().contains(&entry) || entry.capability.id != id {
            return Err(RuntimeError::InvalidOutput);
        }
        self.capabilities
            .restore_metadata(std::slice::from_ref(&entry), &mut self.frontier)
            .map_err(super::completion_fence::publication_error)?;
        if repository.activity_lineage_pending(owner, &producer.work_key)? {
            let parent = repository
                .get_activity(&owner.key, &owner.attempt_id, &producer.work_key)?
                .ok_or(RuntimeError::MissingDependency)?;
            self.restore_record(parent, &mut BTreeSet::new())?;
            self.record_control_capabilities(&producer.work_key, std::slice::from_ref(&entry))?;
            return Ok(());
        }
        if let Some(failure) =
            repository.activity_unavailability(&owner.key, &owner.attempt_id, &producer.work_key)?
        {
            self.target_control
                .binding_failures
                .insert(id.into(), failure);
            return Ok(());
        }
        match stored.restore(
            &self.start,
            &definition,
            &self.batch,
            &self.resources,
            &producer.checkpoint_id,
        ) {
            Ok(output) => {
                if let Some(native) = &output.native {
                    native.validate_stored(
                        &*self.start.connection,
                        self.start.case_root,
                        self.start.cancel,
                    )?;
                    self.record_derived_consumers(native)?;
                    let capture = native.source_capture();
                    let key = domain::structure::canonical_identity("source-capture-v1", capture)?;
                    self.authorized_captures.insert(key, capture.clone());
                }
                self.proofs.insert(id.into(), output.proof);
            }
            Err(RuntimeError::Target(failure)) => {
                self.start.connection.with_immediate_tx(
                    |transaction| -> Result<(), RuntimeError> {
                        StructureRunRepo::new(transaction)
                            .record_activity_unavailability_in_transaction(
                                owner,
                                &producer.work_key,
                                &failure,
                            )?;
                        Ok(())
                    },
                )?;
                self.target_control
                    .binding_failures
                    .insert(id.into(), failure);
            }
            Err(error) => return Err(error),
        }
        Ok(())
    }
}
