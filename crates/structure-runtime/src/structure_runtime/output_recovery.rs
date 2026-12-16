use std::collections::BTreeSet;

use domain::structure::{ActivityState, TargetFailure};
use persistence_sqlite::repositories::{
    structure_activity_repo::StructureActivityRepo, structure_run_repo::StructureRunRepo,
};

use super::{
    coordinator::Coordinator, stored_output::StoredOutput, ActivityDefinition, ActivityOutput,
    ExecutionContext, RuntimeError,
};

impl Coordinator<'_> {
    pub(super) fn defer_unpublished_outputs(
        &mut self,
        keys: &mut BTreeSet<String>,
    ) -> Result<(), RuntimeError> {
        let runs = StructureRunRepo::new(&*self.start.connection);
        for key in keys.iter() {
            if self.states[key] == ActivityState::Succeeded
                && runs.activity_lineage_pending(self.start.owner, key)?
            {
                self.publishing.insert(key.clone());
                self.states.insert(key.clone(), ActivityState::Running);
            }
        }
        keys.retain(|key| !self.publishing.contains(key));
        Ok(())
    }

    pub(super) fn restore_outputs(&mut self, keys: &BTreeSet<String>) -> Result<(), RuntimeError> {
        for key in super::persistence::registration_order(&self.dag, keys)? {
            if self.states[&key] == ActivityState::Succeeded {
                self.restore_output(&key)?;
            }
        }
        Ok(())
    }

    pub(super) fn restore_output(&mut self, key: &str) -> Result<(), RuntimeError> {
        let owner = self.start.owner;
        let repository = StructureRunRepo::new(&*self.start.connection);
        let activity = StructureActivityRepo::new(&*self.start.connection)
            .get(&owner.key.case_id, &self.activity_run_id, key)?
            .ok_or(RuntimeError::LostOwner)?;
        let receipt_id = activity
            .output_receipt
            .as_deref()
            .ok_or(RuntimeError::InvalidOutput)?;
        let checkpoint = repository
            .get_checkpoint(&owner.key, &owner.attempt_id, key, receipt_id)?
            .ok_or(RuntimeError::InvalidOutput)?;
        let stored: StoredOutput =
            serde_json::from_value(checkpoint.payload).map_err(|_| RuntimeError::InvalidOutput)?;
        let unavailable = repository
            .activity_unavailability(&owner.key, &owner.attempt_id, key)?
            .or(self.target_control.unavailable_dependency(&self.dag, key)?);
        if let Some(failure) = unavailable {
            return self.restore_unavailable(key, &stored, failure);
        }
        let definition = self
            .dag
            .get(key)
            .ok_or(RuntimeError::InvalidDefinition)?
            .clone();
        let output = stored
            .restore(
                &self.start,
                &definition,
                &self.batch,
                &self.resources,
                receipt_id,
            )
            .and_then(|output| {
                self.validate_restored_output(key, &definition, &output)?;
                Ok(output)
            });
        let output = match output {
            Ok(output) => output,
            Err(RuntimeError::Target(failure)) => {
                return self.restore_unavailable(key, &stored, failure);
            }
            Err(error) => return Err(error),
        };
        self.release_output(key, output)?;
        Ok(())
    }

    fn restore_unavailable(
        &mut self,
        key: &str,
        stored: &StoredOutput,
        failure: TargetFailure,
    ) -> Result<(), RuntimeError> {
        self.capabilities
            .restore_metadata(stored.capabilities(), &mut self.frontier)?;
        self.record_control_capabilities(key, stored.capabilities())?;
        self.withhold_output(key, failure);
        Ok(())
    }

    fn validate_restored_output(
        &self,
        key: &str,
        definition: &ActivityDefinition,
        output: &ActivityOutput,
    ) -> Result<(), RuntimeError> {
        self.validate_inputs(definition, output)?;
        if let Some(native) = &output.native {
            native.validate_stored(
                &*self.start.connection,
                self.start.case_root,
                self.start.cancel,
            )?;
        }
        self.start
            .registry
            .get(&definition.work.adapter_id, &definition.work.operation_id)
            .ok_or(RuntimeError::MissingOperation)?
            .restore(
                definition,
                output,
                &ExecutionContext {
                    connection: persistence_sqlite::CaseReadAccess::read(&*self.start.connection),
                    case_root: self.start.case_root,
                    request: self.start.request,
                    owner: self.start.owner,
                    batch: &self.batch,
                    input_proofs: &self.proofs,
                    cancel: self.start.cancel,
                    resources: &self.resources,
                    consumers: &self.target_control.consumers(key)?,
                },
            )
    }
}
