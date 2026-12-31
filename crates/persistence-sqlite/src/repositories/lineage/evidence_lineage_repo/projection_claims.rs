use rusqlite::{params, Transaction};

use super::{
    storage, EvidenceLineageRepo, LineageRepoError, LineageRepoResult, ProjectionClaim,
    ProjectionProgress, ProjectionState,
};

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub fn claim_projection_in_transaction(
        &self,
        tx: &crate::CaseWriteTx<'_>,
        case_id: &str,
        intent_id: &str,
        owner_id: &str,
        now_ms: u64,
        lease_ms: u32,
    ) -> LineageRepoResult<ProjectionClaim>
    where
        M: crate::CaseWriteMode,
    {
        self.claim_projection_in_transaction_raw(
            tx.transaction(),
            case_id,
            intent_id,
            owner_id,
            now_ms,
            lease_ms,
        )
    }

    pub(crate) fn claim_projection_in_transaction_raw(
        &self,
        tx: &Transaction<'_>,
        case_id: &str,
        intent_id: &str,
        owner_id: &str,
        now_ms: u64,
        lease_ms: u32,
    ) -> LineageRepoResult<ProjectionClaim>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction(tx)?;
        storage::require_case(self.conn, case_id)?;
        storage::text(owner_id)?;
        if owner_id.len() > 512 || !(1..=300_000).contains(&lease_ms) {
            return Err(LineageRepoError::Invalid("projection lease"));
        }
        let deadline = now_ms
            .checked_add(u64::from(lease_ms))
            .ok_or(LineageRepoError::Limit("projection lease deadline"))?;
        storage::number(deadline)?;
        storage::atomic(tx, || {
            let intent = self
                .projection_intent(case_id, intent_id)?
                .ok_or(LineageRepoError::NotFound("projection intent"))?;
            if !matches!(
                intent.state,
                ProjectionState::Pending | ProjectionState::Failed
            ) {
                return Err(LineageRepoError::LostProjectionOwner);
            }
            let number = intent
                .claim
                .as_ref()
                .map_or_else(
                    || self.projection_attempt_number(case_id, intent_id),
                    |claim| Ok(claim.attempt_number),
                )?
                .checked_add(1)
                .filter(|number| *number <= i32::MAX as u32)
                .ok_or(LineageRepoError::Limit("projection attempts"))?;
            let changed=self.conn.execute(
                "UPDATE lineage_projection_intents SET state='running',owner_id=?3,
                    attempt_number=?4,lease_until_ms=?5,failure_code=NULL
                 WHERE case_id=?1 AND intent_id=?2 AND state IN ('pending','failed') AND attempt_number=?6",
                params![case_id,intent_id,owner_id,number,deadline,number-1],
            )?;
            if changed != 1 {
                return Err(LineageRepoError::LostProjectionOwner);
            }
            Ok(ProjectionClaim {
                case_id: case_id.into(),
                intent_id: intent_id.into(),
                owner_id: owner_id.into(),
                attempt_number: number,
            })
        })
    }

    /// Give a matching, still-valid attempt time to finish a publication batch.
    /// A renewal is part of the caller's write transaction, not a new claim.
    pub fn renew_projection_lease_if_due_in_transaction(
        &self,
        tx: &crate::CaseWriteTx<'_>,
        claim: &ProjectionClaim,
        progress: &ProjectionProgress,
        now_ms: u64,
        lease_ms: u32,
    ) -> LineageRepoResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction(tx.transaction())?;
        claim.validate()?;
        progress.validate()?;
        let (now, deadline) = projection_lease_window(now_ms, lease_ms)?;
        let due = storage::number(now_ms + u64::from(lease_ms / 2))?;
        let changed = self
            .conn
            .prepare_cached(
                "UPDATE lineage_projection_intents SET lease_until_ms=?7
             WHERE case_id=?1 AND intent_id=?2 AND owner_id=?3 AND attempt_number=?4
                AND state='running' AND completed_items=?5 AND cursor IS ?6
                AND lease_until_ms>?8 AND lease_until_ms<=?9",
            )?
            .execute(params![
                claim.case_id,
                claim.intent_id,
                claim.owner_id,
                claim.attempt_number,
                progress.completed_items,
                progress.cursor,
                deadline,
                now,
                due,
            ])?;
        Ok(changed == 1)
    }

    #[cfg(feature = "test-fixtures")]
    pub fn checkpoint_projection_in_transaction(
        &self,
        tx: &crate::CaseWriteTx<'_>,
        claim: &ProjectionClaim,
        progress: &ProjectionProgress,
        now_ms: u64,
        lease_ms: u32,
    ) -> LineageRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.checkpoint_projection_in_transaction_raw(
            tx.transaction(),
            claim,
            progress,
            now_ms,
            lease_ms,
        )
    }

    pub(crate) fn checkpoint_projection_in_transaction_raw(
        &self,
        tx: &Transaction<'_>,
        claim: &ProjectionClaim,
        progress: &ProjectionProgress,
        now_ms: u64,
        lease_ms: u32,
    ) -> LineageRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction(tx)?;
        claim.validate()?;
        progress.validate()?;
        self.require_projection_progress(claim, progress, false, None)?;
        let (now, deadline) = projection_lease_window(now_ms, lease_ms)?;
        let changed = self.conn.execute(
            "UPDATE lineage_projection_intents SET completed_items=?5,cursor=?6,lease_until_ms=?7
             WHERE case_id=?1 AND intent_id=?2 AND owner_id=?3 AND attempt_number=?4
                AND state='running' AND lease_until_ms>?8 AND completed_items<=?5",
            params![
                claim.case_id,
                claim.intent_id,
                claim.owner_id,
                claim.attempt_number,
                progress.completed_items,
                progress.cursor,
                deadline,
                now
            ],
        )?;
        require_changed(changed)
    }

    pub fn finish_projection_in_transaction(
        &self,
        tx: &crate::CaseWriteTx<'_>,
        claim: &ProjectionClaim,
        progress: &ProjectionProgress,
        now_ms: u64,
        failure_code: Option<&str>,
    ) -> LineageRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.finish_projection_in_transaction_raw(
            tx.transaction(),
            claim,
            progress,
            now_ms,
            failure_code,
        )
    }

    pub(crate) fn finish_projection_in_transaction_raw(
        &self,
        tx: &Transaction<'_>,
        claim: &ProjectionClaim,
        progress: &ProjectionProgress,
        now_ms: u64,
        failure_code: Option<&str>,
    ) -> LineageRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction(tx)?;
        claim.validate()?;
        progress.validate()?;
        if let Some(code) = failure_code {
            storage::text(code)?;
            if code.len() > 512 {
                return Err(LineageRepoError::Limit("projection failure code"));
            }
        }
        if failure_code.is_none() && progress.cursor.is_some() {
            return Err(LineageRepoError::Invalid(
                "completed projection has continuation",
            ));
        }
        if self.require_projection_progress(claim, progress, true, failure_code)? {
            return Ok(());
        }
        let state = if failure_code.is_some() {
            "failed"
        } else {
            "completed"
        };
        let changed = self.conn.execute(
            "UPDATE lineage_projection_intents SET state=?5,lease_until_ms=NULL,
                completed_items=?6,cursor=?7,failure_code=?8
             WHERE case_id=?1 AND intent_id=?2 AND owner_id=?3 AND attempt_number=?4
                AND state='running' AND lease_until_ms>?9 AND completed_items<=?6",
            params![
                claim.case_id,
                claim.intent_id,
                claim.owner_id,
                claim.attempt_number,
                state,
                progress.completed_items,
                progress.cursor,
                failure_code,
                storage::number(now_ms)?
            ],
        )?;
        require_changed(changed)
    }

    fn projection_attempt_number(&self, case_id: &str, intent_id: &str) -> LineageRepoResult<u32> {
        Ok(self.conn.query_row(
            "SELECT attempt_number FROM lineage_projection_intents WHERE case_id=?1 AND intent_id=?2",
            params![case_id,intent_id],|row| row.get(0),
        )?)
    }

    fn require_projection_progress(
        &self,
        claim: &ProjectionClaim,
        progress: &ProjectionProgress,
        allow_terminal: bool,
        failure: Option<&str>,
    ) -> LineageRepoResult<bool> {
        let current = self
            .projection_intent(&claim.case_id, &claim.intent_id)?
            .ok_or(LineageRepoError::NotFound("projection intent"))?;
        if current.claim.as_ref() != Some(claim) {
            return Err(LineageRepoError::LostProjectionOwner);
        }
        if current.state != ProjectionState::Running {
            if allow_terminal
                && matches!(
                    current.state,
                    ProjectionState::Completed | ProjectionState::Failed
                )
                && current.progress == *progress
                && current.failure_code.as_deref() == failure
            {
                return Ok(true);
            }
            return Err(LineageRepoError::LostProjectionOwner);
        }
        if progress.completed_items < current.progress.completed_items
            || (progress.completed_items == current.progress.completed_items
                && progress.cursor != current.progress.cursor)
        {
            return Err(LineageRepoError::Conflict("projection checkpoint progress"));
        }
        Ok(false)
    }
}

fn projection_lease_window(now_ms: u64, lease_ms: u32) -> LineageRepoResult<(i64, i64)> {
    if !(1..=300_000).contains(&lease_ms) {
        return Err(LineageRepoError::Invalid("projection lease"));
    }
    let deadline = now_ms
        .checked_add(u64::from(lease_ms))
        .ok_or(LineageRepoError::Limit("projection lease deadline"))?;
    Ok((storage::number(now_ms)?, storage::number(deadline)?))
}

fn require_changed(changed: usize) -> LineageRepoResult<()> {
    if changed != 1 {
        return Err(LineageRepoError::LostProjectionOwner);
    }
    Ok(())
}
