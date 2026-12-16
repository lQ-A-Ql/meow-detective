use domain::structure::{RunOwner, RunRecoveryStage, RunState};
use rusqlite::{params, OptionalExtension};

use crate::repositories::StructureRunRepo;

use super::{RunControlError, RunControlResult, RunControlScope, StructureRunControlRepo};

impl<M: crate::CaseAccessMode> StructureRunControlRepo<'_, M> {
    /// Only the exact empty preparation-failed attempt may use this control transition.
    pub(super) fn settle_preparation_cancel_in_transaction(
        &self,
        owner: &RunOwner,
        request_cancel: bool,
    ) -> RunControlResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        if self.conn.transaction_state(Some(rusqlite::MAIN_DB))?
            != rusqlite::TransactionState::Write
        {
            return Err(RunControlError::Transaction);
        }
        let Some(job) = self.preparation_cancellation_job(owner)? else {
            return Ok(false);
        };
        let runs = StructureRunRepo::<M>::from_conn(self.conn);
        let intent = self.cancellation(owner)? == Some(RunControlScope::Run);
        if !request_cancel && !intent {
            return Ok(false);
        }
        if !intent {
            self.conn.execute(
                "INSERT INTO structure_run_cancellations
                    (case_id,run_id,attempt_id,owner_id,target_id,scope_kind)
                 VALUES(?1,?2,?3,?4,'','run')",
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    owner.attempt_id,
                    owner.owner_id
                ],
            )?;
        }
        self.transition_preparation_cancel(owner, &job)?;
        runs.clear_recovery_failure_in_transaction(owner, RunState::Cancelled)?;
        Ok(true)
    }

    /// The shared read predicate for summary capability and atomic execution.
    pub(super) fn preparation_cancellation_job(
        &self,
        owner: &RunOwner,
    ) -> RunControlResult<Option<String>> {
        let run = self.current(owner)?;
        if run.state != RunState::Interrupted {
            return Ok(None);
        }
        let runs = StructureRunRepo::<M>::from_conn(self.conn);
        if !runs
            .recovery_failure(owner)?
            .is_some_and(|failure| failure.stage == RunRecoveryStage::Preparation)
            || self.attempt_has_cancelled_content(owner)?
        {
            return Ok(None);
        }
        let job = run.registration.job_id.ok_or(RunControlError::JobBinding)?;
        let eligible = self.conn.query_row(
            "SELECT status='failed' AND started_at IS NULL FROM jobs WHERE id=?1 AND case_id=?2",
            params![job, owner.key.case_id], |row| row.get::<_, bool>(0),
        ).optional()?.ok_or(RunControlError::JobBinding)?;
        Ok(eligible.then_some(job))
    }

    fn transition_preparation_cancel(&self, owner: &RunOwner, job: &str) -> RunControlResult<()>
    where
        M: crate::CaseWriteMode,
    {
        // Migration 0100 permits this one exception only while the preparation
        // diagnosis, cancellation intent, empty content and failed Job still agree.
        for statement in [
            "UPDATE structure_runs SET state='cancelled' WHERE case_id=?1 AND run_id=?2
                AND current_attempt_id=?3 AND owner_id=?4 AND state='interrupted'",
            "UPDATE structure_run_attempts SET state='cancelled' WHERE case_id=?1 AND run_id=?2
                AND attempt_id=?3 AND owner_id=?4 AND state='interrupted'",
        ] {
            if self.conn.execute(
                statement,
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    owner.attempt_id,
                    owner.owner_id
                ],
            )? != 1
            {
                return Err(RunControlError::LostOwner);
            }
        }
        let changed = self.conn.execute(
            "UPDATE jobs SET status='cancelled',detail='Structure run cancelled before execution',
                finished_at=COALESCE(finished_at,datetime('now'))
             WHERE id=?1 AND case_id=?2 AND status='failed' AND started_at IS NULL",
            params![job, owner.key.case_id],
        )?;
        if changed != 1 {
            return Err(RunControlError::JobBinding);
        }
        // The diagnosis-clear API emits the standard StateChanged visibility event.
        // No successful outcome, receipt or publication is inserted.
        Ok(())
    }
}
