use domain::structure::RunOwner;
use rusqlite::params;

use super::{FollowupProjection, StructureLifecycleRepo};
use crate::DbResult;

impl StructureLifecycleRepo<'_> {
    pub fn enqueue_followup(
        &self,
        owner: &RunOwner,
        projection_kind: &str,
        requested_version: u64,
    ) -> DbResult<()> {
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

    pub fn list_pending_followups(
        &self,
        case_id: &str,
        limit: u16,
    ) -> DbResult<Vec<FollowupProjection>> {
        let mut statement = self.conn.prepare(
            "SELECT run_id,attempt_id,projection_kind,requested_version,completed_version,status,last_error
             FROM structure_followup_projections
             WHERE case_id=?1 AND status='pending'
             ORDER BY updated_at,run_id,projection_kind LIMIT ?2",
        )?;
        let rows = statement.query_map(params![case_id, limit], |row| {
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
    ) -> DbResult<()> {
        self.conn.execute(
            "UPDATE structure_followup_projections
             SET completed_version=MAX(completed_version,?5),status='completed',
                 last_error=NULL,updated_at=datetime('now')
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND projection_kind=?4
               AND requested_version<=?5",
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

    pub fn mark_followup_failed(
        &self,
        case_id: &str,
        run_id: &str,
        attempt_id: &str,
        projection_kind: &str,
        message: &str,
    ) -> DbResult<()> {
        self.conn.execute(
            "UPDATE structure_followup_projections
             SET status='failed',last_error=?5,updated_at=datetime('now')
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND projection_kind=?4",
            params![case_id, run_id, attempt_id, projection_kind, message],
        )?;
        Ok(())
    }
}
