use domain::structure::{RunOwner, RunState};
use rusqlite::params;

use crate::repositories::structure_run_repo::{RunRecord, StructureRunRepo};

use super::{
    model::label, RunControlError, RunControlResult, RunControlRetry, RunControlScope,
    RunRetryIntent, StructureRunControlRepo,
};

impl<M: crate::CaseAccessMode> StructureRunControlRepo<'_, M> {
    /// Create the owned attempt, its exact selection and original Job admission atomically.
    pub fn retry(
        &self,
        previous: &RunOwner,
        expected: RunState,
        next: &RunOwner,
        scope: &RunControlScope,
        client_request_key: &str,
    ) -> RunControlResult<RunControlRetry>
    where
        M: crate::CaseWriteMode,
    {
        if !self.conn.is_autocommit() {
            return self.retry_in_transaction(previous, expected, next, scope, client_request_key);
        }
        let transaction = self.write()?;
        let retried =
            self.retry_in_transaction(previous, expected, next, scope, client_request_key)?;
        transaction.commit()?;
        Ok(retried)
    }

    /// The caller commits processing admission, attempt selection and Job admission together.
    pub fn retry_in_transaction(
        &self,
        previous: &RunOwner,
        expected: RunState,
        next: &RunOwner,
        scope: &RunControlScope,
        client_request_key: &str,
    ) -> RunControlResult<RunControlRetry>
    where
        M: crate::CaseWriteMode,
    {
        if self.conn.transaction_state(Some(rusqlite::MAIN_DB))?
            != rusqlite::TransactionState::Write
        {
            return Err(RunControlError::Transaction);
        }
        label(client_request_key)?;
        scope.validate()?;
        previous
            .validate()
            .map_err(|_| RunControlError::InvalidScope)?;
        next.validate().map_err(|_| RunControlError::InvalidScope)?;
        if let Some(intent) = self.find_retry(&previous.key, client_request_key)? {
            if intent.previous != *previous
                || intent.previous_state != expected
                || intent.next != *next
                || intent.scope != *scope
            {
                return Err(RunControlError::Conflict);
            }
            let attempt = StructureRunRepo::<M>::from_conn(self.conn)
                .get_attempt(&next.key, &next.attempt_id)?
                .filter(|attempt| attempt.owner == *next)
                .ok_or(RunControlError::InvalidRecord)?;
            return Ok(RunControlRetry {
                created: false,
                attempt,
            });
        }
        let run = self.current(previous)?;
        if run.state != expected
            || !(expected.allows_retry()
                || expected == RunState::Succeeded
                    && *scope == RunControlScope::Run
                    && self.can_regenerate(previous)?)
        {
            return Err(RunControlError::NotRetryable);
        }
        if previous.key != next.key || previous.attempt_id == next.attempt_id {
            return Err(RunControlError::InvalidScope);
        }
        self.validate_scope(previous, &run, scope, true)?;
        let job = self.require_job(&run)?;
        let attempt = StructureRunRepo::<M>::from_conn(self.conn)
            .replace_attempt_in_transaction(previous, expected, next)?;
        self.save_retry(&RunRetryIntent {
            previous: previous.clone(),
            previous_state: expected,
            next: next.clone(),
            scope: scope.clone(),
            client_request_key: client_request_key.into(),
        })?;
        self.readmit_job(next, &job)?;
        Ok(RunControlRetry {
            created: true,
            attempt,
        })
    }

    pub fn can_regenerate(&self, owner: &RunOwner) -> RunControlResult<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM structure_regenerable_attempts
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND owner_id=?4)",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id
            ],
            |row| row.get(0),
        )?)
    }

    fn require_job(&self, run: &RunRecord) -> RunControlResult<String> {
        let job = run
            .registration
            .job_id
            .as_ref()
            .ok_or(RunControlError::JobBinding)?;
        let owned: bool = self.conn.query_row(
            "SELECT EXISTS (
                SELECT 1 FROM jobs WHERE id=?1 AND case_id=?2
                    AND status IN ('pending','running','cancelling','completed','failed','cancelled')
            ) AND NOT EXISTS (
                SELECT 1 FROM structure_runs WHERE job_id=?1
                    AND (case_id<>?2 OR run_id<>?3)
                    AND state IN ('queued','running')
            )",
            params![job,run.key().case_id,run.key().run_id],
            |row| row.get(0),
        )?;
        if !owned {
            return Err(RunControlError::JobBinding);
        }
        Ok(job.clone())
    }

    fn save_retry(&self, intent: &RunRetryIntent) -> RunControlResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "INSERT INTO structure_run_retry_intents (
                case_id,run_id,attempt_id,owner_id,previous_attempt_id,previous_owner_id,
                previous_state,client_request_key,scope_json
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![
                intent.next.key.case_id,
                intent.next.key.run_id,
                intent.next.attempt_id,
                intent.next.owner_id,
                intent.previous.attempt_id,
                intent.previous.owner_id,
                intent.previous_state.as_str(),
                intent.client_request_key,
                serde_json::to_string(&intent.scope).map_err(|_| RunControlError::InvalidScope)?,
            ],
        )?;
        Ok(())
    }

    pub(super) fn readmit_job(&self, next: &RunOwner, job: &str) -> RunControlResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let updated = self.conn.execute(
            "UPDATE jobs SET status='pending',progress=0,detail='Structure retry queued',
                started_at=NULL,finished_at=NULL,warning_count=0,skipped_count=0,failed_count=0,
                partial=0,current_partition=NULL,completed_partitions=0,total_partitions=0,
                partition_progress=0
             WHERE id=?1 AND case_id=?2
                AND EXISTS (
                    SELECT 1 FROM structure_runs WHERE case_id=?2 AND run_id=?3
                        AND current_attempt_id=?4 AND owner_id=?5 AND job_id=?1 AND state='queued'
                )",
            params![
                job,
                next.key.case_id,
                next.key.run_id,
                next.attempt_id,
                next.owner_id
            ],
        )?;
        if updated != 1 {
            return Err(RunControlError::JobBinding);
        }
        Ok(())
    }
}
