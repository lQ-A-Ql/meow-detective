use domain::structure::RunOwner;
use rusqlite::params;
use rusqlite::OptionalExtension;

use super::{FollowupProjection, StructureLifecycleRepo};
use crate::DbResult;

impl<M: crate::CaseAccessMode> StructureLifecycleRepo<'_, M> {
    pub fn case_projection_publication(
        &self,
        case_id: &str,
    ) -> DbResult<Option<(i64, String, bool)>> {
        Ok(self.conn.query_row(
            "SELECT generation,input_identity,published FROM case_projection_publications WHERE case_id=?1",
            [case_id],
            |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
        ).optional()?)
    }

    pub fn begin_case_projection(&self, case_id: &str, input_identity: &str) -> DbResult<i64>
    where
        M: crate::CaseWriteMode,
    {
        Ok(self.conn.query_row(
            "INSERT INTO case_projection_publications(case_id,generation,input_identity,published)
             VALUES(?1,1,?2,0)
             ON CONFLICT(case_id) DO UPDATE SET generation=generation+1,
                 input_identity=excluded.input_identity,published=0 RETURNING generation",
            params![case_id, input_identity],
            |row| row.get(0),
        )?)
    }

    pub fn publish_case_projection(&self, case_id: &str, generation: i64) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let changed = self.conn.execute(
            "UPDATE case_projection_publications SET published=1
             WHERE case_id=?1 AND generation=?2 AND published=0",
            params![case_id, generation],
        )?;
        if changed != 1 {
            return Err(crate::DbError::SourceRevisionChanged);
        }
        Ok(())
    }

    pub fn has_pending_case_projection(&self, case_id: &str) -> DbResult<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM structure_followup_projections
              WHERE case_id=?1 AND status='pending' AND projection_kind='case-graph')",
            [case_id],
            |row| row.get(0),
        )?)
    }

    pub fn completed_source_projection(
        &self,
        case_id: &str,
        source_id: &str,
    ) -> DbResult<Option<String>> {
        Ok(self.conn.query_row("SELECT generation FROM case_projection_source_receipts WHERE case_id=?1 AND source_id=?2",
            params![case_id,source_id], |row| row.get(0)).optional()?)
    }
    pub fn complete_source_projection(
        &self,
        case_id: &str,
        source_id: &str,
        generation: &str,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute("INSERT INTO case_projection_source_receipts(case_id,source_id,generation) VALUES(?1,?2,?3)
            ON CONFLICT(case_id,source_id) DO UPDATE SET generation=excluded.generation", params![case_id,source_id,generation])?;
        Ok(())
    }
    pub fn request_case_projection(&self, owner: &RunOwner) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "INSERT INTO structure_followup_projections(
                case_id,run_id,attempt_id,projection_kind,requested_version,status
             ) VALUES(?1,?2,?3,'case-graph',1,'pending')
             ON CONFLICT(case_id,run_id,attempt_id,projection_kind) DO UPDATE SET
                 requested_version=requested_version+1,status='pending',last_error=NULL,
                 updated_at=datetime('now')",
            params![owner.key.case_id, owner.key.run_id, owner.attempt_id],
        )?;
        Ok(())
    }
    pub fn enqueue_followup(
        &self,
        owner: &RunOwner,
        projection_kind: &str,
        requested_version: u64,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "INSERT INTO structure_followup_projections(
                case_id,run_id,attempt_id,projection_kind,requested_version,status
             ) VALUES(?1,?2,?3,?4,?5,'pending')
             ON CONFLICT(case_id,run_id,attempt_id,projection_kind) DO UPDATE SET
                requested_version=MAX(requested_version,excluded.requested_version),
                status='pending',last_error=NULL,updated_at=datetime('now')",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                projection_kind,
                requested_version as i64
            ],
        )?;
        Ok(())
    }

    pub fn list_pending_followups(&self, case_id: &str) -> DbResult<Vec<FollowupProjection>> {
        let mut statement = self.conn.prepare(
            "SELECT run_id,attempt_id,projection_kind,requested_version,completed_version,status,last_error
             FROM structure_followup_projections
             WHERE case_id=?1 AND status='pending' AND projection_kind='case-graph'
             ORDER BY run_id,attempt_id,projection_kind",
        )?;
        let rows = statement.query_map(params![case_id], |row| {
            Ok(FollowupProjection {
                run_id: row.get(0)?,
                attempt_id: row.get(1)?,
                projection_kind: row.get(2)?,
                requested_version: row.get(3)?,
                completed_version: row.get(4)?,
                status: row.get(5)?,
                last_error: row.get(6)?,
            })
        })?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn mark_followup_completed(
        &self,
        case_id: &str,
        run_id: &str,
        attempt_id: &str,
        projection_kind: &str,
        completed_version: u64,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "UPDATE structure_followup_projections
             SET completed_version=MAX(completed_version,?5),
                 status=CASE WHEN requested_version<=?5 THEN 'completed' ELSE 'pending' END,
                 last_error=NULL,updated_at=datetime('now')
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND projection_kind=?4
               AND completed_version<=?5",
            params![
                case_id,
                run_id,
                attempt_id,
                projection_kind,
                completed_version as i64
            ],
        )?;
        Ok(())
    }
}
