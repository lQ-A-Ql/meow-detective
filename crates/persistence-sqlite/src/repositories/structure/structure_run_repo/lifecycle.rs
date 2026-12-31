use domain::structure::{RunOwner, RunState};
use rusqlite::params;

use super::{RunAttemptRecord, RunEvent, RunRepoError, RunRepoResult, StructureRunRepo};

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub fn transition(
        &self,
        owner: &RunOwner,
        expected: RunState,
        next: RunState,
    ) -> RunRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let transaction = self.write()?;
        self.transition_in_transaction(owner, expected, next)?;
        transaction.commit()?;
        Ok(())
    }

    /// The caller commits final targets, input fences and the run outcome together.
    /// Any error must abort the caller's transaction.
    pub fn transition_in_transaction(
        &self,
        owner: &RunOwner,
        expected: RunState,
        next: RunState,
    ) -> RunRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction()?;
        owner.validate()?;
        expected.transition(next)?;
        self.require_owner(owner, expected)?;
        self.require_finishable(owner, next)?;
        let updated = self.conn.execute(
            "UPDATE structure_runs SET state=?6
             WHERE case_id=?1 AND run_id=?2 AND current_attempt_id=?3 AND owner_id=?4 AND state=?5",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id,
                expected.as_str(),
                next.as_str(),
            ],
        )?;
        if updated != 1 {
            return Err(RunRepoError::LostOwner);
        }
        let updated = self.conn.execute(
            "UPDATE structure_run_attempts SET state=?6
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND owner_id=?4 AND state=?5",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id,
                expected.as_str(),
                next.as_str(),
            ],
        )?;
        if updated != 1 {
            return Err(RunRepoError::LostOwner);
        }
        self.append_event(owner, &RunEvent::StateChanged { state: next })?;
        Ok(())
    }

    pub fn retry(
        &self,
        previous: &RunOwner,
        expected: RunState,
        next: &RunOwner,
    ) -> RunRepoResult<RunAttemptRecord>
    where
        M: crate::CaseWriteMode,
    {
        let transaction = self.write()?;
        let attempt = self.retry_in_transaction(previous, expected, next)?;
        transaction.commit()?;
        Ok(attempt)
    }

    /// The caller commits the new attempt, its selection and Job admission together.
    /// Any error must abort the caller's transaction.
    pub fn retry_in_transaction(
        &self,
        previous: &RunOwner,
        expected: RunState,
        next: &RunOwner,
    ) -> RunRepoResult<RunAttemptRecord>
    where
        M: crate::CaseWriteMode,
    {
        if !expected.allows_retry() {
            return Err(RunRepoError::Invalid("retry requires a retryable attempt"));
        }
        self.replace_attempt_in_transaction(previous, expected, next)
    }

    /// A successful run can only be replaced through the guarded regeneration transition.
    pub(in crate::repositories) fn replace_attempt_in_transaction(
        &self,
        previous: &RunOwner,
        expected: RunState,
        next: &RunOwner,
    ) -> RunRepoResult<RunAttemptRecord>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction()?;
        previous.validate()?;
        next.validate()?;
        if !(expected.allows_retry() || expected == RunState::Succeeded)
            || previous.key != next.key
            || previous.attempt_id == next.attempt_id
        {
            return Err(RunRepoError::Invalid(
                "retry requires a new attempt in the same run",
            ));
        }
        let prior = self
            .get_attempt(&previous.key, &previous.attempt_id)?
            .filter(|attempt| attempt.owner == *previous && attempt.state == expected)
            .ok_or(RunRepoError::LostOwner)?;
        if let Some(existing) = self.get_attempt(&next.key, &next.attempt_id)? {
            let current = self.get(&next.key)?.ok_or(RunRepoError::NotFound)?;
            if existing.owner != *next
                || existing.number != prior.number + 1
                || current.registration.owner != *next
            {
                return Err(RunRepoError::Conflict("attempt_id"));
            }
            return Ok(existing);
        }
        self.require_owner(previous, expected)?;
        let number = prior
            .number
            .checked_add(1)
            .filter(|number| *number <= i32::MAX as u32)
            .ok_or(RunRepoError::Limit("attempt number"))?;
        self.insert_attempt(next, number)?;
        let updated = self.conn.execute(
            "UPDATE structure_runs SET current_attempt_id=?6, owner_id=?7, attempt_number=?8, state='queued'
             WHERE case_id=?1 AND run_id=?2 AND current_attempt_id=?3 AND owner_id=?4 AND state=?5",
            params![
                previous.key.case_id, previous.key.run_id, previous.attempt_id, previous.owner_id,
                expected.as_str(), next.attempt_id, next.owner_id, number,
            ],
        )?;
        if updated != 1 {
            return Err(RunRepoError::LostOwner);
        }
        self.append_event(
            next,
            &RunEvent::StateChanged {
                state: RunState::Queued,
            },
        )?;
        Ok(RunAttemptRecord {
            owner: next.clone(),
            number,
            state: RunState::Queued,
        })
    }
}
