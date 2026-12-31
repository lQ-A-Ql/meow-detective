use domain::structure::{RunOwner, RunRecoveryFailure, RunState};
use rusqlite::{params, OptionalExtension};

use super::{RunRepoError, RunRepoResult, StructureRunRepo};

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    /// Recoverability is attached to one immutable attempt owner, including history.
    pub fn recovery_failure(&self, owner: &RunOwner) -> RunRepoResult<Option<RunRecoveryFailure>> {
        owner.validate()?;
        let row: Option<(Option<String>, Option<String>)> = self
            .conn
            .query_row(
                "SELECT recovery_stage,recovery_code FROM structure_run_attempts
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND owner_id=?4",
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    owner.attempt_id,
                    owner.owner_id
                ],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((stage, code)) = row else {
            return Err(RunRepoError::NotFound);
        };
        match (stage, code) {
            (None, None) => Ok(None),
            (Some(stage), Some(code)) => {
                let failure =
                    serde_json::from_value(serde_json::json!({"stage":stage,"code":code}))?;
                Ok(Some(failure))
            }
            _ => Err(RunRepoError::Invalid(
                "incomplete attempt recovery diagnosis",
            )),
        }
    }

    /// Caller updates Run state, this issue, and its Job projection atomically.
    pub fn record_recovery_failure_in_transaction(
        &self,
        owner: &RunOwner,
        state: RunState,
        failure: &RunRecoveryFailure,
    ) -> RunRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction()?;
        self.require_owner(owner, state)?;
        let changed = self.conn.execute(
            "UPDATE structure_run_attempts SET recovery_stage=?5,recovery_code=?6
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND owner_id=?4
                 AND (recovery_stage IS NOT ?5 OR recovery_code IS NOT ?6)",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id,
                failure.stage.as_str(),
                failure.code.as_str()
            ],
        )?;
        if changed != 0 {
            self.record_recovery_visibility(owner, state)?;
        }
        Ok(())
    }

    pub fn clear_recovery_failure_in_transaction(
        &self,
        owner: &RunOwner,
        state: RunState,
    ) -> RunRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction()?;
        self.require_owner(owner, state)?;
        let changed = self.conn.execute(
            "UPDATE structure_run_attempts SET recovery_stage=NULL,recovery_code=NULL
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND owner_id=?4
                 AND recovery_stage IS NOT NULL",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id
            ],
        )?;
        if changed != 0 {
            self.record_recovery_visibility(owner, state)?;
        }
        Ok(())
    }

    fn record_recovery_visibility(&self, owner: &RunOwner, state: RunState) -> RunRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        // Existing sequence notifications invalidate status queries without fabricating
        // a successful target, activity, or evidence receipt.
        self.append_event(owner, &super::RunEvent::StateChanged { state })?;
        Ok(())
    }
}
