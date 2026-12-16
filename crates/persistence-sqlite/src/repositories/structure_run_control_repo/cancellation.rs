use std::collections::BTreeSet;

use domain::structure::{RunOwner, RunState};
use rusqlite::params;

use super::{RunControlError, RunControlResult, RunControlScope, StructureRunControlRepo};

impl<M: crate::CaseAccessMode> StructureRunControlRepo<'_, M> {
    /// Persist intent only; the existing runtime owns activity cancellation and publication.
    pub fn cancel(&self, owner: &RunOwner, scope: &RunControlScope) -> RunControlResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        let transaction = self.write()?;
        let changed = self.cancel_in_transaction(owner, scope)?;
        transaction.commit()?;
        Ok(changed)
    }

    pub fn cancel_in_transaction(
        &self,
        owner: &RunOwner,
        scope: &RunControlScope,
    ) -> RunControlResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        if self.conn.transaction_state(Some(rusqlite::MAIN_DB))?
            != rusqlite::TransactionState::Write
        {
            return Err(RunControlError::Transaction);
        }
        let run = self.current(owner)?;
        if !matches!(run.state, RunState::Queued | RunState::Running) {
            return Err(RunControlError::LostOwner);
        }
        self.validate_scope(owner, &run, scope, false)?;
        let existing = self.snapshot(owner)?.cancellation;
        if existing == Some(RunControlScope::Run) {
            return Ok(false);
        }
        let changed = match scope {
            RunControlScope::Run => self.insert_cancellation(owner, "", "run")?,
            RunControlScope::Targets { target_ids } => {
                let mut union = match existing {
                    Some(RunControlScope::Targets { target_ids }) => target_ids,
                    _ => BTreeSet::new(),
                };
                union.extend(target_ids.iter().cloned());
                RunControlScope::Targets { target_ids: union }.validate()?;
                let mut changed = false;
                for id in target_ids {
                    changed |= self.insert_cancellation(owner, id, "target")?;
                }
                changed
            }
        };
        Ok(changed)
    }

    fn insert_cancellation(
        &self,
        owner: &RunOwner,
        target_id: &str,
        kind: &str,
    ) -> RunControlResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        Ok(self.conn.execute(
            "INSERT INTO structure_run_cancellations
                (case_id,run_id,attempt_id,owner_id,target_id,scope_kind)
             SELECT ?1,?2,?3,?4,?5,?6 WHERE NOT EXISTS (
                SELECT 1 FROM structure_run_cancellations WHERE case_id=?1 AND run_id=?2
                    AND attempt_id=?3 AND target_id=?5
             )",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id,
                target_id,
                kind
            ],
        )? == 1)
    }
}
