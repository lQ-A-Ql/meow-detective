use crate::DbResult;
use rusqlite::{params, Connection, OptionalExtension};

pub struct JobAdmissionRow {
    pub kind: String,
    pub status: String,
    pub started: bool,
    pub dispatch_started: Option<bool>,
    pub evidence_state: Option<String>,
}

pub struct McpTaskBindingRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    conn: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct McpTaskBinding {
    pub case_id: String,
    pub case_session_id: String,
    pub principal_id: String,
    pub operation: String,
    pub idempotency_key: String,
    pub arguments_blake3: String,
    pub task_id: String,
}

impl<'a, M: crate::CaseAccessMode> McpTaskBindingRepo<'a, M> {
    pub fn new(session: &'a (impl crate::CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            mode: std::marker::PhantomData,
        }
    }

    pub fn find(
        &self,
        case_id: &str,
        principal_id: &str,
        operation: &str,
        idempotency_key: &str,
    ) -> DbResult<Option<McpTaskBinding>> {
        self.conn
            .query_row(
                "SELECT case_id, case_session_id, principal_id, operation,
                        idempotency_key, arguments_blake3, task_id
                 FROM mcp_task_bindings
                 WHERE case_id=?1 AND principal_id=?2 AND operation=?3 AND idempotency_key=?4",
                params![case_id, principal_id, operation, idempotency_key],
                read,
            )
            .optional()
            .map_err(Into::into)
    }

    pub fn insert(&self, binding: &McpTaskBinding) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "INSERT INTO mcp_task_bindings(
                case_id, case_session_id, principal_id, operation,
                idempotency_key, arguments_blake3, task_id, created_at
             ) VALUES (?1,?2,?3,?4,?5,?6,?7,datetime('now'))",
            params![
                binding.case_id,
                binding.case_session_id,
                binding.principal_id,
                binding.operation,
                binding.idempotency_key,
                binding.arguments_blake3,
                binding.task_id,
            ],
        )?;
        Ok(())
    }

    pub fn pending_dispatches(&self, case_id: &str) -> DbResult<Vec<(String, String, String)>> {
        let mut statement = self.conn.prepare(
            "SELECT dispatch.task_id,jobs.kind,dispatch.request_json FROM mcp_task_dispatch AS dispatch
             JOIN jobs ON jobs.id=dispatch.task_id
             WHERE jobs.case_id=?1 AND jobs.status='pending' AND dispatch.started=0 ORDER BY dispatch.task_id",
        )?;
        let rows =
            statement.query_map([case_id], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }
    pub fn prepare_dispatch(&self, task_id: &str, request_json: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "INSERT INTO mcp_task_dispatch(task_id,request_json,started)
             VALUES(?1,?2,(SELECT started_at IS NOT NULL FROM jobs WHERE id=?1))
             ON CONFLICT(task_id) DO NOTHING",
            params![task_id, request_json],
        )?;
        Ok(())
    }
    pub fn awaiting_dispatch(&self, task_id: &str) -> DbResult<bool> {
        Ok(self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM mcp_task_dispatch JOIN jobs ON jobs.id=task_id
             WHERE task_id=?1 AND started=0 AND jobs.status='pending')",
            [task_id],
            |row| row.get(0),
        )?)
    }
    pub fn dispatch_request(&self, task_id: &str) -> DbResult<String> {
        Ok(self.conn.query_row(
            "SELECT request_json FROM mcp_task_dispatch WHERE task_id=?1",
            [task_id],
            |row| row.get(0),
        )?)
    }
    /// Read the ownership markers without loading task inputs or dispatch payloads.
    pub fn admission(&self, case: &str, id: &domain::JobId) -> DbResult<JobAdmissionRow> {
        Ok(self.conn.query_row(
            "SELECT j.kind,j.status,j.started_at IS NOT NULL,d.started,e.state
             FROM jobs j LEFT JOIN mcp_task_dispatch d ON d.task_id=j.id
             LEFT JOIN evidence_tasks e ON e.task_id=j.id
             WHERE j.case_id=?1 AND j.id=?2
             AND (e.task_id IS NULL OR (e.case_id=j.case_id AND e.kind=j.kind))",
            params![case, id.0],
            |row| {
                Ok(JobAdmissionRow {
                    kind: row.get(0)?,
                    status: row.get(1)?,
                    started: row.get(2)?,
                    dispatch_started: row.get(3)?,
                    evidence_state: row.get(4)?,
                })
            },
        )?)
    }

    pub fn start_job(&self, task_id: &domain::JobId) -> DbResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        let transaction = crate::atomic::AtomicWrite::new(self.conn)?;
        let started = super::job_repo::JobRepo::<M>::from_conn(&transaction).start(task_id)?;
        if started {
            let changed = transaction.execute(
                "UPDATE mcp_task_dispatch SET started=1 WHERE task_id=?1 AND started=0",
                [&task_id.0],
            )?;
            if changed == 0
                && transaction.query_row(
                    "SELECT EXISTS(SELECT 1 FROM mcp_task_dispatch WHERE task_id=?1)",
                    [&task_id.0],
                    |row| row.get::<_, bool>(0),
                )?
            {
                return Err(crate::DbError::System("Dispatch admission rejected".into()));
            }
        }
        transaction.commit()?;
        Ok(started)
    }
}

fn read(row: &rusqlite::Row<'_>) -> rusqlite::Result<McpTaskBinding> {
    Ok(McpTaskBinding {
        case_id: row.get(0)?,
        case_session_id: row.get(1)?,
        principal_id: row.get(2)?,
        operation: row.get(3)?,
        idempotency_key: row.get(4)?,
        arguments_blake3: row.get(5)?,
        task_id: row.get(6)?,
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/repositories/mcp_task_binding_repo.rs"]
mod tests;
