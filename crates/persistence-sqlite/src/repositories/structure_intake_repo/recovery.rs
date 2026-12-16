use domain::structure::{
    BootstrapActivityDefinition, RunOwner, StructureInputRef, StructureSubmission,
};
use rusqlite::{params, OptionalExtension, Transaction, TransactionBehavior};

use super::{StructureIntakeError, StructureIntakeRepo, StructureIntakeState};

impl<M: crate::CaseAccessMode> StructureIntakeRepo<'_, M> {
    /// Claims an unowned pending ticket or recovers it from an earlier attempt in the same run.
    /// Returns true only when an existing different owner was replaced.
    pub fn recover_pending_for_run(
        &self,
        owner: &RunOwner,
        definition: &BootstrapActivityDefinition,
    ) -> Result<bool, StructureIntakeError>
    where
        M: crate::CaseWriteMode,
    {
        owner
            .validate()
            .map_err(|_| StructureIntakeError::InvalidAuthorization)?;
        definition
            .validate()
            .map_err(|_| StructureIntakeError::InvalidAuthorization)?;
        if !self.connection.is_autocommit()
            || definition.bootstrap.input.case_id != owner.key.case_id
        {
            return Err(StructureIntakeError::InvalidAuthorization);
        }
        let transaction =
            Transaction::new_unchecked(self.connection, TransactionBehavior::Immediate)
                .map_err(crate::DbError::from)?;
        let current_number = self.require_recovery_attempt(owner, definition)?;
        let input = &definition.bootstrap.input;
        let stored = self
            .find(&input.case_id, &input.ticket_id)?
            .ok_or(StructureIntakeError::NotFound)?;
        if stored.input != *input || stored.request_sha256 != definition.bootstrap.request_sha256 {
            return Err(StructureIntakeError::InvalidAuthorization);
        }
        let locator: serde_json::Value = serde_json::from_str(&stored.locator_json)?;
        if locator.get("definition") != Some(&serde_json::to_value(&definition.bootstrap)?) {
            return Err(StructureIntakeError::InvalidAuthorization);
        }
        if stored.state != StructureIntakeState::Pending {
            return Err(StructureIntakeError::LostOwner);
        }
        let previous_owner = stored.owner_id;
        if previous_owner.as_deref() == Some(owner.owner_id.as_str()) {
            transaction.commit().map_err(crate::DbError::from)?;
            return Ok(false);
        }
        if let Some(previous_owner) = &previous_owner {
            self.require_recoverable_owner(owner, definition, previous_owner, current_number)?;
        }
        let recovered = previous_owner.is_some();
        let updated = self
            .connection
            .execute(
                "UPDATE structure_intakes SET owner_id=?4
             WHERE case_id=?1 AND ticket_id=?2 AND owner_id IS ?3 AND state='pending'
                AND request_sha256=?5 AND source_id=?6 AND acquisition_id=?7",
                params![
                    input.case_id,
                    input.ticket_id,
                    previous_owner,
                    owner.owner_id,
                    definition.bootstrap.request_sha256,
                    input.source_id,
                    input.acquisition_id.0,
                ],
            )
            .map_err(crate::DbError::from)?;
        if updated != 1 {
            return Err(StructureIntakeError::LostOwner);
        }
        transaction.commit().map_err(crate::DbError::from)?;
        if recovered {
            domain::structure::revoke_source_revision(&input.case_id, &input.source_id);
        }
        Ok(recovered)
    }

    fn require_recovery_attempt(
        &self,
        owner: &RunOwner,
        definition: &BootstrapActivityDefinition,
    ) -> Result<u32, StructureIntakeError> {
        let work_key = definition
            .key()
            .map_err(|_| StructureIntakeError::InvalidAuthorization)?;
        let row: Option<(String, String, String, String, u32)> = self.connection.query_row(
            "SELECT run.request_schema,run.request_sha256,run.request_json,
                    definition.definition_json,attempt.attempt_number
             FROM structure_runs AS run
             JOIN structure_run_attempts AS attempt ON attempt.case_id=run.case_id
                AND attempt.run_id=run.run_id AND attempt.attempt_id=run.current_attempt_id
             JOIN structure_run_activity_links AS link ON link.case_id=attempt.case_id
                AND link.run_id=attempt.run_id AND link.attempt_id=attempt.attempt_id
                AND link.activity_run_id=attempt.activity_run_id
             JOIN structure_run_activity_definitions AS definition ON definition.case_id=link.case_id
                AND definition.run_id=link.run_id AND definition.work_key=link.work_key
             JOIN structure_activities AS activity ON activity.case_id=link.case_id
                AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
             WHERE run.case_id=?1 AND run.run_id=?2 AND run.current_attempt_id=?3
                AND run.owner_id=?4 AND run.state='running'
                AND attempt.owner_id=?4 AND attempt.state='running' AND link.work_key=?5
                AND activity.attempt_id=?3 AND activity.owner_id=?4 AND activity.state='running'
                AND activity.definition_sha256=definition.definition_sha256
                AND activity.definition_sha256=?6 AND activity.target_id=?7",
            params![
                owner.key.case_id, owner.key.run_id, owner.attempt_id, owner.owner_id, work_key,
                definition.definition_digest().map_err(|_| StructureIntakeError::InvalidAuthorization)?,
                definition.input_subject_id,
            ],
            |row| Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?,row.get(4)?)),
        ).optional().map_err(crate::DbError::from)?;
        let (schema, digest, request, activity, number) =
            row.ok_or(StructureIntakeError::LostOwner)?;
        let activity: BootstrapActivityDefinition = serde_json::from_str(&activity)?;
        let submission: StructureSubmission = serde_json::from_str(&request)?;
        if schema != "structure-submission-v1"
            || digest != definition.bootstrap.request_sha256
            || activity != *definition
            || submission.case_id != owner.key.case_id
            || submission
                .fingerprint()
                .map_err(|_| StructureIntakeError::InvalidAuthorization)?
                != digest
            || !submission.inputs.contains(&StructureInputRef::Intake {
                intake: definition.bootstrap.input.clone(),
            })
        {
            return Err(StructureIntakeError::InvalidAuthorization);
        }
        Ok(number)
    }

    fn require_recoverable_owner(
        &self,
        owner: &RunOwner,
        definition: &BootstrapActivityDefinition,
        previous_owner: &str,
        current_number: u32,
    ) -> Result<(), StructureIntakeError> {
        let authorized: bool = self
            .connection
            .query_row(
                "SELECT EXISTS(
                SELECT 1 FROM structure_run_attempts AS attempt
                JOIN structure_run_activity_links AS link ON link.case_id=attempt.case_id
                    AND link.run_id=attempt.run_id AND link.attempt_id=attempt.attempt_id
                    AND link.activity_run_id=attempt.activity_run_id
                JOIN structure_activities AS activity ON activity.case_id=link.case_id
                    AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
                WHERE attempt.case_id=?1 AND attempt.run_id=?2 AND attempt.owner_id=?3
                    AND attempt.attempt_number<?4
                    AND attempt.state IN ('interrupted','partial','failed','cancelled')
                    AND link.work_key=?5 AND activity.attempt_id=attempt.attempt_id
                    AND activity.owner_id=?3
                    AND activity.state IN ('pending','ready','admitted','running')
                    AND activity.definition_sha256=?6 AND activity.target_id=?7
             )",
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    previous_owner,
                    current_number,
                    definition
                        .key()
                        .map_err(|_| StructureIntakeError::InvalidAuthorization)?,
                    definition
                        .definition_digest()
                        .map_err(|_| StructureIntakeError::InvalidAuthorization)?,
                    definition.input_subject_id,
                ],
                |row| row.get(0),
            )
            .map_err(crate::DbError::from)?;
        if !authorized {
            return Err(StructureIntakeError::LostOwner);
        }
        Ok(())
    }
}
