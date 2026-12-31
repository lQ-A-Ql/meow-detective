use crate::connection::{DbError, DbResult};
use domain::{structure::RunState, JobId};
use rusqlite::{params, Connection, OptionalExtension};
use uuid::Uuid;

pub struct JobRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    conn: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

#[derive(Debug, Clone)]
pub struct JobSummaryRow {
    pub id: JobId,
    pub kind: String,
    pub status: String,
    pub progress: u32,
    pub detail: String,
    pub warning_count: u32,
    pub skipped_count: u32,
    pub failed_count: u32,
    pub partial: bool,
    pub current_partition: Option<String>,
    pub completed_partitions: u32,
    pub total_partitions: u32,
    pub partition_progress: u32,
    pub created_at: String,
    pub finished_at: Option<String>,
}

impl<'a, M: crate::CaseAccessMode> JobRepo<'a, M> {
    pub fn new(session: &'a (impl crate::CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            mode: std::marker::PhantomData,
        }
    }

    pub fn create(&self, case_id: &str, kind: &str) -> DbResult<JobId>
    where
        M: crate::CaseWriteMode,
    {
        let id = JobId(Uuid::new_v4().to_string());
        self.conn.execute(
            "INSERT INTO jobs (id, case_id, kind, status, progress, detail) VALUES (?1, ?2, ?3, 'pending', 0, '')",
            params![id.0, case_id, kind],
        )?;
        Ok(id)
    }

    /// Admission has completed and the worker is about to execute.
    pub fn start(&self, id: &JobId) -> DbResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        Ok(self.conn.execute(
            "UPDATE jobs SET status='running', started_at=COALESCE(started_at,datetime('now'))
             WHERE id=?1 AND status='pending'",
            [&id.0],
        )? == 1)
    }

    pub fn update_progress(&self, id: &JobId, progress: u32, detail: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "UPDATE jobs SET progress = ?1, detail = ?2 WHERE id = ?3 AND status IN ('pending','running')",
            params![progress, detail, id.0],
        )?;
        Ok(())
    }

    pub fn has_active_kind_with_detail_prefix(
        &self,
        kind: &str,
        detail_prefix: &str,
    ) -> DbResult<bool> {
        let exists = self.conn.query_row(
            "SELECT EXISTS(
                 SELECT 1 FROM jobs
                 WHERE kind = ?1
                   AND detail LIKE ?2 || '%'
                   AND status IN ('running', 'pending', 'cancelling')
             )",
            params![kind, detail_prefix],
            |row| row.get::<_, bool>(0),
        )?;
        Ok(exists)
    }

    pub fn update_outcome_counts(
        &self,
        id: &JobId,
        warning_count: u32,
        skipped_count: u32,
        failed_count: u32,
        partial: bool,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "UPDATE jobs SET warning_count = ?1, skipped_count = ?2, failed_count = ?3, partial = ?4
             WHERE id = ?5 AND status IN ('pending','running','cancelling')",
            params![
                warning_count,
                skipped_count,
                failed_count,
                if partial { 1 } else { 0 },
                id.0
            ],
        )?;
        Ok(())
    }

    pub fn update_partition_progress(
        &self,
        id: &JobId,
        current_partition: &str,
        completed: u32,
        total: u32,
        partition_pct: u32,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "UPDATE jobs SET current_partition = ?1, completed_partitions = ?2, total_partitions = ?3, partition_progress = ?4
             WHERE id = ?5 AND status IN ('pending','running','cancelling')",
            params![current_partition, completed, total, partition_pct, id.0],
        )?;
        Ok(())
    }

    pub fn complete(&self, id: &JobId, detail: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        require_transition(self.complete_if_active(id, detail)?)
    }

    /// A committed result wins a cancellation requested after publication.
    pub fn complete_committed(&self, id: &JobId, detail: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let updated = self.conn.execute("UPDATE jobs SET status='completed',progress=100,detail=?1,finished_at=datetime('now') WHERE id=?2 AND status IN ('running','pending','cancelling')", params![detail,id.0])?;
        require_transition(updated == 1)
    }

    pub fn publish_run_outcome(
        &self,
        id: &JobId,
        state: RunState,
        detail: &str,
        warning_count: u32,
        skipped_count: u32,
        failed_count: u32,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let status = match state {
            RunState::Succeeded | RunState::Partial => "completed",
            RunState::Cancelled => "cancelled",
            RunState::Failed | RunState::Interrupted => "failed",
            _ => return Err(DbError::System("invalid published job state".into())),
        };
        let updated = self.conn.execute(
            "UPDATE jobs SET status=?2,progress=CASE WHEN ?2='completed' THEN 100 ELSE progress END,
                detail=?3,warning_count=?4,skipped_count=?5,failed_count=?6,partial=?7,
                finished_at=COALESCE(finished_at,datetime('now'))
             WHERE id=?1",
            params![
                id.0,
                status,
                detail,
                warning_count,
                skipped_count,
                failed_count,
                state == RunState::Partial
            ],
        )?;
        if updated != 1 {
            return Err(DbError::System(
                "published job outcome was not found".into(),
            ));
        }
        Ok(())
    }

    pub fn complete_if_active(&self, id: &JobId, detail: &str) -> DbResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        let updated = self.conn.execute(
            "UPDATE jobs
             SET status = 'completed', progress = 100, detail = ?1, finished_at = datetime('now')
             WHERE id = ?2 AND status IN ('running', 'pending')",
            params![detail, id.0],
        )?;
        Ok(updated > 0)
    }

    pub fn complete_report(&self, case_id: &str, id: &JobId, file_name: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        require_transition(self.conn.execute(
            "UPDATE jobs SET status='completed',progress=100,detail=?3,finished_at=datetime('now')
             WHERE case_id=?1 AND id=?2 AND kind='Report export' AND status IN ('running','cancelling')",
            params![case_id, id.0, file_name],
        )? == 1)
    }

    pub fn finalize_early_cancel(&self, id: &JobId) -> DbResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        Ok(self.conn.execute(
            "UPDATE jobs SET status='cancelled',detail='Cancelled before execution',finished_at=datetime('now')
             WHERE id=?1 AND status='cancelling' AND started_at IS NULL", [&id.0],
        )? == 1)
    }

    pub fn settle_error(&self, id: &JobId, cancelled: bool, detail: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let status = if cancelled { "cancelled" } else { "failed" };
        require_transition(
            self.conn.execute(
                "UPDATE jobs SET status=?2,detail=?3,finished_at=datetime('now')
             WHERE id=?1 AND status IN ('pending','running','cancelling')",
                params![id.0, status, detail],
            )? == 1,
        )
    }

    pub fn cancel_pending_report(&self, id: &JobId, reason: &str) -> DbResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        Ok(self.conn.execute(
            "UPDATE jobs SET status='cancelled',detail=?2,finished_at=datetime('now')
             WHERE id=?1 AND kind='Report export' AND status='pending'",
            params![id.0, reason],
        )? == 1)
    }

    pub fn fail_pending(&self, case_id: &str, id: &JobId, detail: &str) -> DbResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        Ok(self.conn.execute(
            "UPDATE jobs SET status='failed',detail=?3,finished_at=datetime('now')
             WHERE case_id=?1 AND id=?2 AND status='pending'",
            params![case_id, id.0, detail],
        )? == 1)
    }

    pub fn fail(&self, id: &JobId, detail: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "UPDATE jobs
             SET status = 'failed', detail = ?1, finished_at = datetime('now')
             WHERE id = ?2 AND status IN ('running', 'pending')",
            params![detail, id.0],
        )?;
        Ok(())
    }

    /// Recover a job whose worker disappeared while cancellation was draining.
    pub fn fail_interrupted(&self, id: &JobId, detail: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "UPDATE jobs
             SET status = 'failed', detail = ?1, finished_at = datetime('now')
             WHERE id = ?2 AND status IN ('running', 'pending', 'cancelling')",
            params![detail, id.0],
        )?;
        Ok(())
    }

    pub fn mark_cancelling(&self, id: &JobId, detail: &str) -> DbResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        let updated = self.conn.execute(
            "UPDATE jobs
             SET status = 'cancelling', detail = ?1
             WHERE id = ?2 AND status IN ('running', 'pending')",
            params![detail, id.0],
        )?;
        Ok(updated > 0)
    }

    pub fn cancel(&self, id: &JobId, detail: &str) -> DbResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        let updated = self.conn.execute(
            "UPDATE jobs
             SET status = 'cancelled', detail = ?1, finished_at = datetime('now')
             WHERE id = ?2 AND status IN ('running', 'pending', 'cancelling')",
            params![detail, id.0],
        )?;
        Ok(updated > 0)
    }

    /// Pending jobs have no live worker after a process restart either.
    pub fn find_interrupted(&self) -> DbResult<Vec<JobId>> {
        let mut stmt = self.conn.prepare(
            "SELECT job.id FROM jobs AS job
                WHERE job.status IN ('pending', 'running', 'cancelling')
                AND NOT EXISTS(SELECT 1 FROM structure_runs AS run WHERE run.job_id=job.id)",
        )?;
        let rows = stmt.query_map([], |row| {
            let raw: String = row.get(0)?;
            Ok(JobId(raw))
        })?;
        let mut result = Vec::new();
        for r in rows {
            result.push(r?);
        }
        Ok(result)
    }

    pub fn list_recent(&self, limit: usize) -> DbResult<Vec<JobSummaryRow>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, kind, status, progress, detail,
                    warning_count, skipped_count, failed_count, partial,
                    current_partition, completed_partitions, total_partitions, partition_progress,
                    created_at, finished_at
             FROM jobs
             ORDER BY
                 CASE
                     WHEN status IN ('running', 'pending', 'cancelling') THEN 0
                     WHEN status = 'failed' THEN 1
                     ELSE 2
                 END,
                 COALESCE(finished_at, created_at) DESC,
                 created_at DESC
             LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], |row| {
            Ok(JobSummaryRow {
                id: JobId(row.get(0)?),
                kind: row.get(1)?,
                status: row.get(2)?,
                progress: row.get(3)?,
                detail: row.get(4)?,
                warning_count: row.get::<_, Option<u32>>(5)?.unwrap_or(0),
                skipped_count: row.get::<_, Option<u32>>(6)?.unwrap_or(0),
                failed_count: row.get::<_, Option<u32>>(7)?.unwrap_or(0),
                partial: row.get::<_, Option<bool>>(8)?.unwrap_or(false),
                current_partition: row.get(9)?,
                completed_partitions: row.get::<_, Option<u32>>(10)?.unwrap_or(0),
                total_partitions: row.get::<_, Option<u32>>(11)?.unwrap_or(0),
                partition_progress: row.get::<_, Option<u32>>(12)?.unwrap_or(0),
                created_at: row.get(13)?,
                finished_at: row.get(14)?,
            })
        })?;
        let mut result = Vec::new();
        for r in rows {
            result.push(r?);
        }
        Ok(result)
    }

    pub fn find_by_id(&self, id: &JobId) -> DbResult<Option<JobSummaryRow>> {
        self.conn
            .query_row(
                "SELECT id, kind, status, progress, detail,
                        warning_count, skipped_count, failed_count, partial,
                        current_partition, completed_partitions, total_partitions, partition_progress,
                        created_at, finished_at
                 FROM jobs WHERE id = ?1",
                [&id.0],
                |row| {
                    Ok(JobSummaryRow {
                        id: JobId(row.get(0)?),
                        kind: row.get(1)?,
                        status: row.get(2)?,
                        progress: row.get(3)?,
                        detail: row.get(4)?,
                        warning_count: row.get::<_, Option<u32>>(5)?.unwrap_or(0),
                        skipped_count: row.get::<_, Option<u32>>(6)?.unwrap_or(0),
                        failed_count: row.get::<_, Option<u32>>(7)?.unwrap_or(0),
                        partial: row.get::<_, Option<bool>>(8)?.unwrap_or(false),
                        current_partition: row.get(9)?,
                        completed_partitions: row.get::<_, Option<u32>>(10)?.unwrap_or(0),
                        total_partitions: row.get::<_, Option<u32>>(11)?.unwrap_or(0),
                        partition_progress: row.get::<_, Option<u32>>(12)?.unwrap_or(0),
                        created_at: row.get(13)?,
                        finished_at: row.get(14)?,
                    })
                },
            )
            .optional()
            .map_err(Into::into)
    }
}

fn require_transition(changed: bool) -> DbResult<()> {
    if changed {
        Ok(())
    } else {
        Err(DbError::System(
            "Job transition rejected: job is missing or already terminal".into(),
        ))
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/repositories/job_repo.rs"]
mod tests;
