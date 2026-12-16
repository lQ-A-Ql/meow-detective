use domain::structure::{RunOwner, StructureSubmission};
use rusqlite::{Transaction, TransactionBehavior};

use crate::repositories::structure_run_repo::{RunRecord, StructureRunRepo};

use super::{RunControlError, RunControlResult, StructureRunControlRepo};

impl<M: crate::CaseAccessMode> StructureRunControlRepo<'_, M> {
    pub(super) fn write(&self) -> RunControlResult<Transaction<'_>>
    where
        M: crate::CaseWriteMode,
    {
        if !self.conn.is_autocommit() {
            return Err(RunControlError::Transaction);
        }
        Ok(Transaction::new_unchecked(
            self.conn,
            TransactionBehavior::Immediate,
        )?)
    }

    pub(super) fn current(&self, owner: &RunOwner) -> RunControlResult<RunRecord> {
        owner
            .validate()
            .map_err(|_| RunControlError::InvalidScope)?;
        let runs = StructureRunRepo::<M>::from_conn(self.conn);
        let run = runs.get(&owner.key)?.ok_or(RunControlError::LostOwner)?;
        let attempt = runs
            .get_attempt(&owner.key, &owner.attempt_id)?
            .ok_or(RunControlError::LostOwner)?;
        if run.registration.owner != *owner
            || attempt.owner != *owner
            || attempt.state != run.state
            || attempt.number != run.attempt_number
        {
            return Err(RunControlError::LostOwner);
        }
        Ok(run)
    }

    pub(super) fn submission(&self, run: &RunRecord) -> RunControlResult<StructureSubmission> {
        let registration = &run.registration;
        if registration.request.schema != "structure-submission-v1" {
            return Err(RunControlError::InvalidRecord);
        }
        let submission: StructureSubmission =
            serde_json::from_value(registration.request.payload.clone())
                .map_err(|_| RunControlError::InvalidRecord)?;
        if submission.case_id != registration.owner.key.case_id
            || submission
                .fingerprint()
                .map_err(|_| RunControlError::InvalidRecord)?
                != registration.request.request_sha256
        {
            return Err(RunControlError::InvalidRecord);
        }
        Ok(submission)
    }
}
