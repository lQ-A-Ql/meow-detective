use domain::structure::{RunOwner, RunState};
use rusqlite::{params, OptionalExtension};

use super::{RunRepoResult, StructureRunRepo};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RunBindingProgress {
    pub next_position: u32,
    pub complete: bool,
}

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub fn binding_progress(
        &self,
        owner: &RunOwner,
        adapter: &str,
        operation: &str,
        anchor: &str,
    ) -> RunRepoResult<RunBindingProgress> {
        let progress = self
            .conn
            .query_row(
                "SELECT next_position,complete FROM structure_run_binding_progress
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3
                AND adapter_id=?4 AND operation_id=?5 AND anchor_id=?6",
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    owner.attempt_id,
                    adapter,
                    operation,
                    anchor
                ],
                |row| {
                    Ok(RunBindingProgress {
                        next_position: row.get(0)?,
                        complete: row.get(1)?,
                    })
                },
            )
            .optional()?;
        Ok(progress.unwrap_or_default())
    }

    pub fn save_binding_progress_in_transaction(
        &self,
        owner: &RunOwner,
        adapter: &str,
        operation: &str,
        anchor: &str,
        progress: RunBindingProgress,
    ) -> RunRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction()?;
        self.require_owner(owner, RunState::Running)?;
        self.conn.execute(
            "INSERT INTO structure_run_binding_progress
                (case_id,run_id,attempt_id,adapter_id,operation_id,anchor_id,next_position,complete)
             VALUES (?1,?2,?3,?4,?5,?6,?7,?8)
             ON CONFLICT(case_id,run_id,attempt_id,adapter_id,operation_id,anchor_id)
             DO UPDATE SET next_position=excluded.next_position,complete=excluded.complete",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                adapter,
                operation,
                anchor,
                progress.next_position,
                progress.complete
            ],
        )?;
        Ok(())
    }
}
