use domain::structure::{
    ActivityState, BootstrapActivityDefinition, RunOwner, RunState, StructureBootstrapResult,
    StructureInputRef, StructureSubmission, TargetFailure,
};
use rusqlite::{params, OptionalExtension};

use crate::repositories::{
    structure_activity_repo::{ActivityRecord, StructureActivityRepo},
    structure_intake_repo::{StructureIntakeRepo, StructureIntakeState},
    structure_run_repo::{RunEvent, StructureRunRepo},
};

use super::{
    RunInputSourceReceipt, StructureRunInputError, StructureRunInputRepo, StructureRunInputResult,
};

impl<M: crate::CaseAccessMode> StructureRunInputRepo<'_, M> {
    pub(super) fn require_authorization(
        &self,
        owner: &RunOwner,
        definition: &BootstrapActivityDefinition,
        result: &StructureBootstrapResult,
        original_receipt: Option<&RunInputSourceReceipt>,
    ) -> StructureRunInputResult<(String, u64)> {
        let runs = StructureRunRepo::<M>::from_conn(self.connection);
        let run = runs
            .get(&owner.key)?
            .ok_or(StructureRunInputError::LostOwner)?;
        let attempt = runs
            .get_attempt(&owner.key, &owner.attempt_id)?
            .ok_or(StructureRunInputError::LostOwner)?;
        if run.registration.owner != *owner
            || attempt.owner != *owner
            || run.state != RunState::Running
            || attempt.state != RunState::Running
        {
            return Err(StructureRunInputError::LostOwner);
        }
        let request = &run.registration.request;
        if request.schema != "structure-submission-v1"
            || request.request_sha256 != definition.bootstrap.request_sha256
        {
            return Err(StructureRunInputError::Authorization);
        }
        let submission: StructureSubmission = serde_json::from_value(request.payload.clone())?;
        if submission.fingerprint()? != request.request_sha256
            || submission.case_id != owner.key.case_id
            || !submission.inputs.contains(&StructureInputRef::Intake {
                intake: definition.bootstrap.input.clone(),
            })
        {
            return Err(StructureRunInputError::Authorization);
        }
        let event_sequence = self.require_activity(owner, definition, result)?;
        let producer = self.require_intake(definition, result, &submission)?;
        match result {
            StructureBootstrapResult::Frozen { receipt } => {
                self.require_capture(receipt, original_receipt)?
            }
            StructureBootstrapResult::Observed { receipt } => {
                self.require_observation_capture(receipt, original_receipt)?
            }
            StructureBootstrapResult::Failed { .. } => {
                if original_receipt.is_some() {
                    return Err(StructureRunInputError::Authorization);
                }
            }
        }
        Ok((producer, event_sequence))
    }

    fn require_activity(
        &self,
        owner: &RunOwner,
        definition: &BootstrapActivityDefinition,
        result: &StructureBootstrapResult,
    ) -> StructureRunInputResult<u64> {
        let work_key = definition.key()?;
        let registered: Option<(String, String)> = self
            .connection
            .query_row(
                "SELECT definition.definition_json,definition.definition_sha256
             FROM structure_run_activity_definitions AS definition
             JOIN structure_run_activity_links AS link ON link.case_id=definition.case_id
                AND link.run_id=definition.run_id AND link.work_key=definition.work_key
             WHERE definition.case_id=?1 AND definition.run_id=?2
                AND definition.work_key=?3 AND link.attempt_id=?4",
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    work_key,
                    owner.attempt_id
                ],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let (json, digest) = registered.ok_or(StructureRunInputError::Authorization)?;
        let stored: BootstrapActivityDefinition = serde_json::from_str(&json)?;
        let activity = StructureActivityRepo::<M>::from_conn(self.connection)
            .get(&owner.key.case_id, &owner.activity_run_id()?, &work_key)?
            .ok_or(StructureRunInputError::Authorization)?;
        if stored != *definition
            || digest != definition.definition_digest()?
            || activity.definition_sha256 != digest
            || activity.attempt_id != owner.attempt_id
            || activity.owner_id != owner.owner_id
            || activity.target_id != definition.input_subject_id
            || activity.input_capability_ids != definition.work.input_capability_versions
            || StructureRunRepo::<M>::from_conn(self.connection)
                .dependencies(&owner.key, &work_key)?
                != definition.dependencies
        {
            return Err(StructureRunInputError::Authorization);
        }
        require_outcome(&activity, result)?;
        self.require_event(owner, &activity)
    }

    fn require_event(
        &self,
        owner: &RunOwner,
        activity: &ActivityRecord,
    ) -> StructureRunInputResult<u64> {
        let event: Option<(u64, String)> = self
            .connection
            .query_row(
                "SELECT sequence,event_json FROM structure_run_events
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND work_key=?4
                AND json_extract(event_json,'$.kind')='activity_state_changed'
             ORDER BY sequence DESC LIMIT 1",
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    owner.attempt_id,
                    activity.work_key
                ],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let (sequence, json) = event.ok_or(StructureRunInputError::ActivityOutcome)?;
        match serde_json::from_str::<RunEvent>(&json)? {
            RunEvent::ActivityStateChanged {
                work_key,
                state,
                receipt,
                failure,
            } if work_key == activity.work_key
                && state == activity.state
                && receipt == activity.output_receipt
                && failure == activity.failure =>
            {
                Ok(sequence)
            }
            _ => Err(StructureRunInputError::ActivityOutcome),
        }
    }

    fn require_intake(
        &self,
        definition: &BootstrapActivityDefinition,
        result: &StructureBootstrapResult,
        submission: &StructureSubmission,
    ) -> StructureRunInputResult<String> {
        let input = &definition.bootstrap.input;
        let intake = StructureIntakeRepo::<M>::from_conn(self.connection)
            .find(&input.case_id, &input.ticket_id)?
            .ok_or(StructureRunInputError::Authorization)?;
        if intake.input != *input || intake.request_sha256 != definition.bootstrap.request_sha256 {
            return Err(StructureRunInputError::Authorization);
        }
        let locator: serde_json::Value = serde_json::from_str(&intake.locator_json)?;
        let authorized: domain::structure::StructureBootstrapDefinition = serde_json::from_value(
            locator
                .get("definition")
                .cloned()
                .ok_or(StructureRunInputError::Authorization)?,
        )?;
        if authorized != definition.bootstrap {
            return Err(StructureRunInputError::Authorization);
        }
        let source_options: Option<domain::structure::StructureSourceImportOptions> =
            match locator.get("sourceOptions") {
                Some(options) => serde_json::from_value(options.clone())?,
                None => None,
            };
        let expected_options = submission.import_options.as_ref().and_then(|options| {
            options
                .sources
                .iter()
                .find(|options| options.source_id == input.source_id)
        });
        if source_options.as_ref() != expected_options
            || submission.import_options.is_some() && expected_options.is_none()
        {
            return Err(StructureRunInputError::Authorization);
        }
        let producer = intake
            .owner_id
            .ok_or(StructureRunInputError::IntakeOutcome)?;
        let matches = match result {
            StructureBootstrapResult::Frozen { receipt } => {
                intake.state == StructureIntakeState::Frozen
                    && intake.capture.as_ref() == Some(&receipt.capture)
                    && producer == receipt.owner_id
            }
            StructureBootstrapResult::Observed { receipt } => {
                intake.state == StructureIntakeState::Observed
                    && intake.capture.as_ref() == Some(&receipt.capture)
                    && producer == receipt.owner_id
            }
            StructureBootstrapResult::Failed { failure, .. } => {
                intake.state == StructureIntakeState::Failed
                    && intake.failure.as_ref() == Some(failure)
            }
        };
        if !matches {
            return Err(StructureRunInputError::IntakeOutcome);
        }
        Ok(producer)
    }
}

fn require_outcome(
    activity: &ActivityRecord,
    result: &StructureBootstrapResult,
) -> StructureRunInputResult<()> {
    let matches = match result {
        StructureBootstrapResult::Frozen { receipt } => {
            activity.state == ActivityState::Succeeded
                && activity.output_receipt.as_deref() == Some(receipt.id.as_str())
                && activity.failure.is_none()
        }
        StructureBootstrapResult::Observed { receipt } => {
            activity.state == ActivityState::Succeeded
                && activity.output_receipt.as_deref() == Some(receipt.id.as_str())
                && activity.failure.is_none()
        }
        StructureBootstrapResult::Failed { failure, .. } => {
            let state_matches = match failure {
                TargetFailure::Cancelled { .. } => activity.state == ActivityState::Cancelled,
                _ => matches!(
                    activity.state,
                    ActivityState::Failed | ActivityState::Blocked
                ),
            };
            state_matches
                && activity.output_receipt.is_none()
                && activity.failure.as_ref() == Some(failure)
        }
    };
    if !matches {
        return Err(StructureRunInputError::ActivityOutcome);
    }
    Ok(())
}
