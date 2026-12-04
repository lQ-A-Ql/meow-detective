use std::collections::BTreeSet;

use persistence_sqlite::repositories::structure_run_repo::{RunActivity, StructureRunRepo};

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
        let repository = StructureRunRepo::new(self.start.connection);
        let owner = self.start.owner;
        for dependency in &definition.dependencies {
            if self.dag.get(dependency).is_none() {
                let parent = repository
                    .get_activity(&owner.key, &owner.attempt_id, dependency)?
                    .ok_or(RuntimeError::MissingDependency)?;
                if !parent.registration.activity.state.is_terminal() {
                    self.restore_record(parent, visiting)?;
                }
            }
        }
        visiting.remove(&activity.work_key);
        self.insert(vec![definition])
    }

    pub(super) fn restore_input(&mut self, id: &str) -> Result<(), RuntimeError> {
        let owner = self.start.owner;
        let repository = StructureRunRepo::new(self.start.connection);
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
            serde_json::from_value(checkpoint.payload).map_err(|_| RuntimeError::InvalidOutput)?;
        let entry: super::frontier::CapabilityEntry =
            serde_json::from_value(producer.capability).map_err(|_| RuntimeError::InvalidOutput)?;
        if !stored.capabilities().contains(&entry) || entry.capability.id != id {
            return Err(RuntimeError::InvalidOutput);
        }
        self.capabilities
            .restore_metadata(std::slice::from_ref(&entry), &mut self.frontier)
            .map_err(super::completion_fence::publication_error)?;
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
                        self.start.connection,
                        self.start.case_root,
                        self.start.cancel,
                    )?;
                    let capture = native.source_capture();
                    let key = domain::structure::canonical_identity("source-capture-v1", capture)?;
                    self.authorized_captures.insert(key, capture.clone());
                }
                self.proofs.insert(id.into(), output.proof);
            }
            Err(RuntimeError::Target(failure)) => {
                let transaction = rusqlite::Transaction::new_unchecked(
                    self.start.connection,
                    rusqlite::TransactionBehavior::Immediate,
                )
                .map_err(persistence_sqlite::DbError::from)?;
                StructureRunRepo::new(&transaction).record_activity_unavailability_in_transaction(
                    owner,
                    &producer.work_key,
                    &failure,
                )?;
                transaction
                    .commit()
                    .map_err(persistence_sqlite::DbError::from)?;
                self.target_control
                    .binding_failures
                    .insert(id.into(), failure);
            }
            Err(error) => return Err(error),
        }
        Ok(())
    }
}
