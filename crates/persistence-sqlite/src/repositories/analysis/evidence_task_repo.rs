use crate::{DbError, DbResult};
use rusqlite::{params, Connection, OptionalExtension};

pub struct EvidenceTaskRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    conn: &'a Connection,
    mode: std::marker::PhantomData<M>,
}
#[derive(Debug, Clone)]
pub struct EvidenceTaskRecord {
    pub task_id: String,
    pub case_id: String,
    pub kind: String,
    pub state: String,
    pub request_json: String,
    pub fingerprint: String,
    pub input_json: String,
    pub bytes_processed: u64,
    pub total_bytes: u64,
    pub result_json: Option<String>,
    pub error_code: Option<String>,
}
impl<'a, M: crate::CaseAccessMode> EvidenceTaskRepo<'a, M> {
    pub fn count_all(&self) -> crate::DbResult<u64> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM evidence_tasks", [], |row| row.get(0))?)
    }

    pub fn active_count(&self, case_id: &str) -> DbResult<u64> {
        self.conn.query_row("SELECT COUNT(*) FROM evidence_tasks WHERE case_id=?1 AND state IN ('queued','running','cancelling')",[case_id],|row|row.get(0)).map_err(Into::into)
    }
    pub fn recover_all(&self) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "UPDATE evidence_tasks SET state='failed',error_code='interrupted',updated_at=datetime('now')
             WHERE state IN ('queued','running','cancelling') AND NOT (
                 state='queued' AND EXISTS(
                     SELECT 1 FROM mcp_task_dispatch AS dispatch JOIN jobs ON jobs.id=dispatch.task_id
                     WHERE dispatch.task_id=evidence_tasks.task_id AND dispatch.started=0 AND jobs.status='pending'
                 )
             )",
            [],
        )?;
        Ok(())
    }
    pub fn request_cancel(&self, case_id: &str, task_id: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute("UPDATE evidence_tasks SET state='cancelling',updated_at=datetime('now') WHERE case_id=?1 AND task_id=?2 AND state IN ('queued','running')",params![case_id,task_id])?;
        Ok(())
    }
    pub fn new(session: &'a (impl crate::CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            mode: std::marker::PhantomData,
        }
    }
    pub fn insert(&self, record: &EvidenceTaskRecord) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute("INSERT INTO evidence_tasks(task_id,case_id,kind,state,request_json,fingerprint,input_json,updated_at) VALUES(?1,?2,?3,'queued',?4,?5,?6,datetime('now'))",params![record.task_id,record.case_id,record.kind,record.request_json,record.fingerprint,record.input_json])?;
        Ok(())
    }
    pub fn find(&self, case_id: &str, task_id: &str) -> DbResult<Option<EvidenceTaskRecord>> {
        self.conn.query_row("SELECT task_id,case_id,kind,state,request_json,fingerprint,input_json,bytes_processed,total_bytes,result_json,error_code FROM evidence_tasks WHERE case_id=?1 AND task_id=?2",params![case_id,task_id],read).optional().map_err(Into::into)
    }
    pub fn reusable(
        &self,
        case_id: &str,
        fingerprint: &str,
    ) -> DbResult<Option<EvidenceTaskRecord>> {
        self.conn.query_row("SELECT task_id,case_id,kind,state,request_json,fingerprint,input_json,bytes_processed,total_bytes,result_json,error_code FROM evidence_tasks WHERE case_id=?1 AND fingerprint=?2 AND state IN ('queued','running','cancelling','completed') ORDER BY updated_at DESC LIMIT 1",params![case_id,fingerprint],read).optional().map_err(Into::into)
    }
    pub fn start(&self, case_id: &str, task_id: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        if self.conn.execute(
            "UPDATE evidence_tasks SET state='running',updated_at=datetime('now')
             WHERE case_id=?1 AND task_id=?2 AND state='queued'",
            params![case_id, task_id],
        )? != 1
        {
            return Err(DbError::System("Evidence task admission rejected".into()));
        }
        Ok(())
    }

    pub fn progress(&self, case_id: &str, task_id: &str, bytes: u64, total: u64) -> DbResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        let bytes =
            i64::try_from(bytes).map_err(|_| DbError::System("task byte count overflow".into()))?;
        let total =
            i64::try_from(total).map_err(|_| DbError::System("task total overflow".into()))?;
        Ok(self.conn.execute(
            "UPDATE evidence_tasks SET bytes_processed=?3,total_bytes=?4,updated_at=datetime('now')
             WHERE case_id=?1 AND task_id=?2 AND state='running'
             AND EXISTS(SELECT 1 FROM jobs WHERE id=?2 AND case_id=?1 AND status='running' AND started_at IS NOT NULL)",
            params![case_id, task_id, bytes, total],
        )? == 1)
    }

    /// A committed result takes precedence over a late cancellation request.
    pub fn complete(&self, case_id: &str, task_id: &str, total: u64, result: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let total =
            i64::try_from(total).map_err(|_| DbError::System("task total overflow".into()))?;
        if self.conn.execute(
            "UPDATE evidence_tasks SET state='completed',bytes_processed=?3,total_bytes=?3,
             result_json=?4,error_code=NULL,updated_at=datetime('now')
             WHERE case_id=?1 AND task_id=?2 AND state IN ('queued','running','cancelling')",
            params![case_id, task_id, total, result],
        )? != 1
        {
            return Err(DbError::System("Evidence task transition rejected".into()));
        }
        Ok(())
    }

    pub fn finish(
        &self,
        case_id: &str,
        task_id: &str,
        state: &str,
        result: Option<&str>,
        error: Option<&str>,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let updated = self.conn.execute("UPDATE evidence_tasks SET state=?3,result_json=?4,error_code=?5,updated_at=datetime('now') WHERE case_id=?1 AND task_id=?2 AND state IN ('queued','running','cancelling')",params![case_id,task_id,state,result,error])?;
        if updated != 1 {
            return Err(DbError::System("Evidence task transition rejected".into()));
        }
        Ok(())
    }
    pub fn recover(&self, case_id: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute("UPDATE evidence_tasks SET state='failed',error_code='interrupted',updated_at=datetime('now') WHERE case_id=?1 AND state IN ('queued','running','cancelling')",[case_id])?;
        Ok(())
    }
}
fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<EvidenceTaskRecord> {
    Ok(EvidenceTaskRecord {
        task_id: row.get(0)?,
        case_id: row.get(1)?,
        kind: row.get(2)?,
        state: row.get(3)?,
        request_json: row.get(4)?,
        fingerprint: row.get(5)?,
        input_json: row.get(6)?,
        bytes_processed: row.get(7)?,
        total_bytes: row.get(8)?,
        result_json: row.get(9)?,
        error_code: row.get(10)?,
    })
}
