use domain::structure::{RunKey, RunOwner, RunState};
use rusqlite::{params, OptionalExtension};

use super::{model::label, RunControlError, RunControlResult, StructureRunControlRepo};
use crate::repositories::structure_run_repo::StructureRunRepo;

impl<M: crate::CaseAccessMode> StructureRunControlRepo<'_, M> {
    /// Bind a publication-only retry to its original attempt and request identity.
    pub fn bind_publication_retry(
        &self,
        owner: &RunOwner,
        request_key: &str,
    ) -> RunControlResult<()>
    where
        M: crate::CaseWriteMode,
    {
        label(request_key)?;
        let transaction = self.write()?;
        let run = self.current(owner)?;
        let failure = StructureRunRepo::<M>::from_conn(self.conn).recovery_failure(owner)?;
        if run.state != RunState::Succeeded
            || failure.is_none_or(|failure| {
                failure.stage != domain::structure::RunRecoveryStage::Publication
            })
        {
            return Err(super::RunControlError::NotRetryable);
        }
        if self.resumed_request(&owner.key, request_key)?.is_some() {
            return Err(RunControlError::Conflict);
        }
        if let Some(previous) = self.publication_retry_request(&owner.key, request_key)? {
            if previous != *owner {
                return Err(RunControlError::LostOwner);
            }
            return Ok(());
        }
        self.conn.execute(
            "INSERT INTO structure_run_resume_requests
             (case_id,run_id,attempt_id,owner_id,client_request_key,request_kind)
             VALUES(?1,?2,?3,?4,?5,'publication')",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id,
                request_key
            ],
        )?;
        transaction.commit()?;
        Ok(())
    }

    pub fn publication_retry_request(
        &self,
        key: &RunKey,
        request_key: &str,
    ) -> RunControlResult<Option<RunOwner>> {
        self.request_owner(key, request_key, "publication")
    }

    pub fn resumed_request(
        &self,
        key: &RunKey,
        request_key: &str,
    ) -> RunControlResult<Option<RunOwner>> {
        self.request_owner(key, request_key, "execution")
    }

    fn request_owner(
        &self,
        key: &RunKey,
        request_key: &str,
        kind: &str,
    ) -> RunControlResult<Option<RunOwner>> {
        key.validate().map_err(|_| RunControlError::InvalidScope)?;
        label(request_key)?;
        let row: Option<(String, String, String)> = self
            .conn
            .query_row(
                "SELECT attempt_id,owner_id,request_kind FROM structure_run_resume_requests
             WHERE case_id=?1 AND run_id=?2 AND client_request_key=?3",
                params![key.case_id, key.run_id, request_key],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()?;
        match row {
            Some((attempt_id, owner_id, request_kind)) if request_kind == kind => {
                Ok(Some(RunOwner {
                    key: key.clone(),
                    attempt_id,
                    owner_id,
                }))
            }
            Some(_) | None => Ok(None),
        }
    }

    pub fn resume_completed(&self, owner: &RunOwner, request_key: &str) -> RunControlResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        label(request_key)?;
        let transaction = self.write()?;
        if self
            .publication_retry_request(&owner.key, request_key)?
            .is_some()
        {
            return Err(RunControlError::Conflict);
        }
        if let Some(previous) = self.resumed_request(&owner.key, request_key)? {
            if previous != *owner {
                return Err(RunControlError::LostOwner);
            }
            return Ok(true);
        }
        let run = self.current(owner)?;
        if run.state != RunState::Interrupted {
            return Ok(false);
        }
        let eligible: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM structure_run_activity_links
                WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3)
             AND NOT EXISTS(
                SELECT 1 FROM structure_run_activity_links AS link
                JOIN structure_activities AS activity ON activity.case_id=link.case_id
                    AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
                WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
                    AND (activity.state<>'succeeded' OR activity.owner_id<>?4))
             AND NOT EXISTS(SELECT 1 FROM structure_run_cancellations
                WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3)
             AND NOT EXISTS(SELECT 1 FROM structure_run_targets
                WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3)
             AND NOT EXISTS(SELECT 1 FROM structure_run_events
                WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3
                    AND json_extract(event_json,'$.kind')='goal_result_recorded')",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id
            ],
            |row| row.get(0),
        )?;
        if !eligible {
            return Ok(false);
        }
        self.conn.execute(
            "DELETE FROM structure_run_attempt_outcomes
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND state='interrupted'",
            params![owner.key.case_id, owner.key.run_id, owner.attempt_id],
        )?;
        StructureRunRepo::<M>::from_conn(self.conn).transition_in_transaction(
            owner,
            RunState::Interrupted,
            RunState::Queued,
        )?;
        self.conn.execute(
            "INSERT INTO structure_run_resume_requests
                (case_id,run_id,attempt_id,owner_id,client_request_key)
             VALUES(?1,?2,?3,?4,?5)",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id,
                request_key
            ],
        )?;
        self.readmit_job(
            owner,
            run.registration
                .job_id
                .as_deref()
                .ok_or(RunControlError::JobBinding)?,
        )?;
        transaction.commit()?;
        Ok(true)
    }
}
