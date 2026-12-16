use domain::structure::{
    canonical_identity, ActivityState, RunKey, RunOwner, RunState, TargetFailure,
};
use serde::{Deserialize, Serialize};

use crate::repositories::{
    structure_activity_repo::{ActivityRecord, StructureActivityRepo},
    structure_receipt_repo::StructureReceiptRepo,
};

use super::{storage, RunCheckpoint, RunRepoError, RunRepoResult, StructureRunRepo};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum ActivityAvailability {
    ActivityUnavailable {
        output_receipt: String,
        definition_sha256: String,
        failure: TargetFailure,
    },
}

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    /// The caller commits current availability, final targets and the run outcome together.
    /// The immutable successful activity and its receipt remain unchanged.
    pub fn record_activity_unavailability_in_transaction(
        &self,
        owner: &RunOwner,
        work_key: &str,
        failure: &TargetFailure,
    ) -> RunRepoResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction()?;
        self.require_owner(owner, RunState::Running)?;
        failure
            .validate()
            .map_err(|_| RunRepoError::Invalid("activity availability failure"))?;
        let activity = self.availability_activity(owner, work_key)?;
        let output_receipt = activity
            .output_receipt
            .as_deref()
            .ok_or(RunRepoError::Invalid("activity availability receipt"))?;
        StructureReceiptRepo::<M>::from_conn(self.conn)
            .get_for_run(owner, output_receipt)?
            .ok_or(RunRepoError::Invalid(
                "activity availability receipt association",
            ))?;
        let checkpoint = RunCheckpoint {
            checkpoint_id: availability_id(&activity)?,
            payload: serde_json::to_value(ActivityAvailability::ActivityUnavailable {
                output_receipt: output_receipt.into(),
                definition_sha256: activity.definition_sha256.clone(),
                failure: failure.clone(),
            })?,
        };
        let json = storage::object(&checkpoint.payload)?;
        if let Some(prior) = self.get_checkpoint(
            &owner.key,
            &owner.attempt_id,
            work_key,
            &checkpoint.checkpoint_id,
        )? {
            if prior.payload != checkpoint.payload {
                return Err(RunRepoError::Conflict("activity availability"));
            }
            return Ok(false);
        }
        self.insert_checkpoint(owner, work_key, &checkpoint, &json)?;
        Ok(true)
    }

    /// Historical availability metadata does not renew a source read authorization.
    pub fn activity_unavailability(
        &self,
        key: &RunKey,
        attempt_id: &str,
        work_key: &str,
    ) -> RunRepoResult<Option<TargetFailure>> {
        key.validate()?;
        storage::label(attempt_id)?;
        storage::label(work_key)?;
        let attempt = self
            .get_attempt(key, attempt_id)?
            .ok_or(RunRepoError::NotFound)?;
        let activity = self.availability_activity(&attempt.owner, work_key)?;
        let Some(checkpoint) =
            self.get_checkpoint(key, attempt_id, work_key, &availability_id(&activity)?)?
        else {
            return Ok(None);
        };
        let ActivityAvailability::ActivityUnavailable {
            output_receipt,
            definition_sha256,
            failure,
        } = serde_json::from_value(checkpoint.payload)?;
        if activity.output_receipt.as_deref() != Some(output_receipt.as_str())
            || activity.definition_sha256 != definition_sha256
        {
            return Err(RunRepoError::Invalid("activity availability binding"));
        }
        failure
            .validate()
            .map_err(|_| RunRepoError::Invalid("activity availability failure"))?;
        Ok(Some(failure))
    }

    fn availability_activity(
        &self,
        owner: &RunOwner,
        work_key: &str,
    ) -> RunRepoResult<ActivityRecord> {
        self.require_activity_link(owner, work_key)?;
        let activity = StructureActivityRepo::<M>::from_conn(self.conn)
            .get(&owner.key.case_id, &owner.activity_run_id()?, work_key)?
            .ok_or(RunRepoError::NotFound)?;
        if activity.state != ActivityState::Succeeded
            || activity.attempt_id != owner.attempt_id
            || activity.owner_id != owner.owner_id
        {
            return Err(RunRepoError::Invalid(
                "activity availability requires recorded success",
            ));
        }
        Ok(activity)
    }
}

fn availability_id(activity: &ActivityRecord) -> RunRepoResult<String> {
    canonical_identity(
        "structure-activity-availability-v1",
        &(
            &activity.run_id,
            &activity.work_key,
            &activity.definition_sha256,
            &activity.output_receipt,
        ),
    )
    .map_err(|_| RunRepoError::Invalid("activity availability identity"))
}
