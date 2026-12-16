use domain::structure::{RunOwner, RunState};
use rusqlite::params;

use super::{RunControlError, RunControlResult, StructureRunControlRepo};

impl<M: crate::CaseAccessMode> StructureRunControlRepo<'_, M> {
    /// A current query-time capability, never a substitute for cancellation's write check.
    pub fn can_cancel_run(&self, owner: &RunOwner) -> RunControlResult<bool> {
        let transaction = self
            .conn
            .is_autocommit()
            .then(|| self.conn.unchecked_transaction())
            .transpose()?;
        let result = self.can_cancel_current_run(owner)?;
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(result)
    }

    fn can_cancel_current_run(&self, owner: &RunOwner) -> RunControlResult<bool> {
        let run = match self.current(owner) {
            Ok(run) => run,
            Err(RunControlError::LostOwner) => return Ok(false),
            Err(error) => return Err(error),
        };
        if run.state == RunState::Interrupted {
            return match self.preparation_cancellation_job(owner) {
                Ok(job) => Ok(job.is_some()),
                Err(RunControlError::JobBinding | RunControlError::LostOwner) => Ok(false),
                Err(error) => Err(error),
            };
        }
        if !matches!(run.state, RunState::Queued | RunState::Running) {
            return Ok(false);
        }
        let Some(job) = run.registration.job_id.as_deref() else {
            return Ok(false);
        };
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM jobs WHERE id=?1 AND case_id=?2)
             AND NOT EXISTS(SELECT 1 FROM structure_run_attempt_publications
                 WHERE case_id=?2 AND run_id=?3 AND attempt_id=?4 AND owner_id=?5
                     AND status='published')",
            params![
                job,
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id
            ],
            |row| row.get(0),
        )?)
    }
}
