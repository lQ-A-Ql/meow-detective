use domain::{
    structure::{RunOwner, RunState},
    JobId,
};
use rusqlite::{params, OptionalExtension};

use crate::repositories::{JobRepo, StructureRunRepo};

use super::{RunControlError, RunControlResult, RunControlScope, StructureRunControlRepo};

/// Result of settling cancellation for an attempt that has not produced evidence.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnstartedCancellationSettlement {
    NotHandled,
    AlreadySettled,
    NewlySettled,
}

impl<M: crate::CaseAccessMode> StructureRunControlRepo<'_, M> {
    /// Settle only an empty, unstarted attempt; this creates no evidence outcome.
    /// The caller commits cancellation intent, Run state and its original Job together.
    pub fn settle_unstarted_cancel_in_transaction(
        &self,
        owner: &RunOwner,
        request_cancel: bool,
    ) -> RunControlResult<UnstartedCancellationSettlement>
    where
        M: crate::CaseWriteMode,
    {
        if self.conn.transaction_state(Some(rusqlite::MAIN_DB))?
            != rusqlite::TransactionState::Write
        {
            return Err(RunControlError::Transaction);
        }
        use UnstartedCancellationSettlement::{AlreadySettled, NewlySettled, NotHandled};

        let run = self.current(owner)?;
        if run.state == RunState::Interrupted {
            return if self.settle_preparation_cancel_in_transaction(&run, request_cancel)? {
                Ok(NewlySettled)
            } else {
                Ok(NotHandled)
            };
        }
        if !matches!(run.state, RunState::Queued | RunState::Cancelled) {
            return Ok(NotHandled);
        }
        let intent = self.cancellation(owner)? == Some(RunControlScope::Run);
        if !intent && (!request_cancel || run.state == RunState::Cancelled) {
            return Ok(NotHandled);
        }
        if self.attempt_has_cancelled_content(owner)? {
            return Ok(NotHandled);
        }
        let job = run.registration.job_id.ok_or(RunControlError::JobBinding)?;
        let status: String = self
            .conn
            .query_row(
                "SELECT status FROM jobs WHERE id=?1 AND case_id=?2",
                params![job, owner.key.case_id],
                |row| row.get(0),
            )
            .optional()?
            .ok_or(RunControlError::JobBinding)?;
        // A retry resets its Job admission. Do not infer attempt execution from a
        // stale timestamp; current Run/attempt, Job admission and empty content agree.
        if run.state == RunState::Cancelled && status == "cancelled" {
            return Ok(AlreadySettled);
        }
        if !matches!(status.as_str(), "pending" | "cancelling") {
            return Ok(NotHandled);
        }
        if run.state == RunState::Queued {
            if !intent {
                self.cancel_in_transaction(owner, &RunControlScope::Run)?;
            }
            StructureRunRepo::<M>::from_conn(self.conn).transition_in_transaction(
                owner,
                RunState::Queued,
                RunState::Cancelled,
            )?;
        }
        if !JobRepo::<M>::from_conn(self.conn)
            .cancel(&JobId(job), "Structure run cancelled before execution")?
        {
            return Err(RunControlError::JobBinding);
        }
        Ok(NewlySettled)
    }

    pub(super) fn attempt_has_cancelled_content(&self, owner: &RunOwner) -> RunControlResult<bool> {
        let activity_run_id = owner
            .activity_run_id()
            .map_err(|_| RunControlError::InvalidRecord)?;
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM structure_run_activity_links
                WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3)
             OR EXISTS(SELECT 1 FROM structure_activities WHERE case_id=?1 AND run_id=?4)
             OR EXISTS(SELECT 1 FROM structure_run_inputs
                WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3)
             OR EXISTS(SELECT 1 FROM structure_run_targets
                WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3)
             OR EXISTS(SELECT 1 FROM structure_run_activity_checkpoints
                WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3)
             OR EXISTS(SELECT 1 FROM structure_receipts
                WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3)
             OR EXISTS(SELECT 1 FROM structure_run_attempt_outcomes
                WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3)
             OR EXISTS(SELECT 1 FROM structure_run_attempt_publications
                WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3)",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                activity_run_id
            ],
            |row| row.get(0),
        )?)
    }
}
