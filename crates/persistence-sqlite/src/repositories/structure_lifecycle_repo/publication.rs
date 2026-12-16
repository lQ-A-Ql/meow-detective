use domain::structure::{RunOwner, RunState};
use rusqlite::params;

use super::StructureLifecycleRepo;
use crate::{DbError, DbResult};

impl<M: crate::CaseAccessMode> StructureLifecycleRepo<'_, M> {
    pub fn prepare_publication(
        &self,
        owner: &RunOwner,
        state: RunState,
        summary_sha256: &str,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "INSERT INTO structure_run_attempt_publications(
                case_id,run_id,attempt_id,owner_id,state,summary_sha256,status
             ) VALUES(?1,?2,?3,?4,?5,?6,'prepared')
             ON CONFLICT(case_id,run_id,attempt_id) DO UPDATE SET
                status='prepared',error_code=NULL,error_message=NULL,updated_at=datetime('now')
             WHERE structure_run_attempt_publications.status='failed'
                AND structure_run_attempt_publications.owner_id=excluded.owner_id
                AND structure_run_attempt_publications.state=excluded.state
                AND structure_run_attempt_publications.summary_sha256=excluded.summary_sha256",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id,
                state.as_str(),
                summary_sha256
            ],
        )?;
        Ok(())
    }

    pub fn mark_published(&self, owner: &RunOwner, summary_sha256: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let updated = self.conn.execute(
            "UPDATE structure_run_attempt_publications
             SET status='published',summary_sha256=?4,error_code=NULL,error_message=NULL,
                 published_at=COALESCE(published_at,datetime('now')),updated_at=datetime('now')
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3
               AND status IN ('prepared','published')",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                summary_sha256
            ],
        )?;
        if updated != 1 {
            return Err(DbError::System(
                "attempt publication was not prepared".into(),
            ));
        }
        Ok(())
    }

    pub fn mark_publication_failed(
        &self,
        owner: &RunOwner,
        code: &str,
        message: &str,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "UPDATE structure_run_attempt_publications
             SET status='failed',error_code=?4,error_message=?5,updated_at=datetime('now')
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                code,
                message
            ],
        )?;
        Ok(())
    }
}
