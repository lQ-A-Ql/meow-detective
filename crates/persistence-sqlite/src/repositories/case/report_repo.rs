use crate::connection::DbResult;
use crate::repositories::fingerprint_repo::ForensicFingerprintRepo;
use domain::ForensicFingerprint;
use rusqlite::{params, Connection, OptionalExtension};

const CLEANUP_PENDING: &str = "REPORT_INTERRUPTED_CLEANUP_PENDING";
const ROLLBACK_CLEANUP_PENDING: &str = "REPORT_ROLLBACK_CLEANUP_PENDING:";

pub struct ReportRecord {
    pub id: String,
    pub case_id: String,
    pub template_id: String,
    pub file_name: String,
    pub created_by: String,
    pub status: String,
    pub progress: Option<u32>,
    pub created_at: String,
    pub request_json: String,
    pub error_code: Option<String>,
    pub error_message: Option<String>,
    pub file_size: Option<u64>,
    pub sha256: Option<String>,
}

impl ReportRecord {
    /// The persisted rollback marker is internal; callers retain the failure's original code.
    pub fn public_error_code(&self) -> Option<&str> {
        self.error_code
            .as_deref()
            .map(|code| code.strip_prefix(ROLLBACK_CLEANUP_PENDING).unwrap_or(code))
    }
}

pub struct ReportRepo<'a, M: crate::CaseAccessMode = crate::ReadOnly> {
    conn: &'a Connection,
    mode: std::marker::PhantomData<M>,
}

impl<'a, M: crate::CaseAccessMode> ReportRepo<'a, M> {
    pub fn new(session: &'a (impl crate::CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            mode: std::marker::PhantomData,
        }
    }

    pub fn insert(&self, record: &ReportRecord) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.conn.execute(
            "INSERT INTO reports (id, case_id, template_id, file_name, created_by, status, progress, created_at, request_json)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
            params![
                record.id,
                record.case_id,
                record.template_id,
                record.file_name,
                record.created_by,
                record.status,
                record.progress,
                record.created_at,
                record.request_json,
            ],
        )?;
        ForensicFingerprintRepo::<M>::from_conn(self.conn).upsert_if_available(
            &ForensicFingerprint::for_report(
                &record.id,
                &record.case_id,
                &record.file_name,
                &record.template_id,
            ),
        )?;
        Ok(())
    }

    pub fn count_by_case(&self, case_id: &str) -> DbResult<u32> {
        self.conn
            .query_row(
                "SELECT COUNT(*) FROM reports WHERE case_id = ?1",
                [case_id],
                |row| row.get(0),
            )
            .map_err(Into::into)
    }

    pub fn recovery_candidates(
        &self,
        case_id: &str,
        after: &str,
    ) -> DbResult<Vec<(String, String)>> {
        let mut statement = self.conn.prepare(
            "SELECT id, file_name FROM reports WHERE case_id=?1 AND id>?2
             AND (status='running' OR (status='failed' AND error_code=?3)
                  OR (status IN ('failed','cancelled') AND instr(error_code, ?4)=1))
             ORDER BY id LIMIT 128",
        )?;
        let rows = statement.query_map(
            params![case_id, after, CLEANUP_PENDING, ROLLBACK_CLEANUP_PENDING],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok(rows.collect::<Result<Vec<_>, _>>()?)
    }

    pub fn record_interruption(
        &self,
        case_id: &str,
        id: &str,
        cleanup_pending: bool,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        let rollback = self.conn.execute(
            "UPDATE reports
             SET error_code=CASE WHEN ?3 THEN error_code ELSE substr(error_code, length(?4)+1) END
             WHERE case_id=?1 AND id=?2 AND status IN ('failed','cancelled')
             AND instr(error_code, ?4)=1",
            params![case_id, id, cleanup_pending, ROLLBACK_CLEANUP_PENDING],
        )?;
        if rollback == 1 {
            return Ok(());
        }
        let (code, message) = if cleanup_pending {
            (
                CLEANUP_PENDING,
                "报告生成已中断，残留文件将在下次打开案件时重试清理",
            )
        } else {
            ("REPORT_INTERRUPTED", "报告生成进程已经中断")
        };
        require_updated(self.conn.execute(
            "UPDATE reports SET status='failed', error_code=?3, error_message=?4
             WHERE case_id=?1 AND id=?2
             AND (status='running' OR (status='failed' AND error_code=?5))",
            params![case_id, id, code, message, CLEANUP_PENDING],
        )?)
    }

    pub fn list_by_case(&self, case_id: &str) -> DbResult<Vec<ReportRecord>> {
        let mut stmt = self.conn.prepare(
            "SELECT id, case_id, template_id, file_name, created_by, status, progress, created_at, request_json, error_code, error_message, file_size, sha256
             FROM reports WHERE case_id = ?1 ORDER BY created_at DESC",
        )?;
        let rows = stmt.query_map(params![case_id], |row| {
            Ok(ReportRecord {
                id: row.get(0)?,
                case_id: row.get(1)?,
                template_id: row.get(2)?,
                file_name: row.get(3)?,
                created_by: row.get(4)?,
                status: row.get(5)?,
                progress: row.get(6)?,
                created_at: row.get(7)?,
                request_json: row.get(8)?,
                error_code: row.get(9)?,
                error_message: row.get(10)?,
                file_size: row.get(11)?,
                sha256: row.get(12)?,
            })
        })?;
        let mut records = Vec::new();
        for row in rows {
            records.push(row?);
        }
        Ok(records)
    }

    pub fn update_status(&self, id: &str, status: &str, progress: Option<u32>) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        require_updated(self.conn.execute(
            "UPDATE reports SET status = ?1, progress = ?2 WHERE id = ?3 AND status = 'running'",
            params![status, progress, id],
        )?)
    }

    pub fn complete(&self, id: &str, size: u64, sha256: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        require_updated(self.conn.execute("UPDATE reports SET status = 'completed', progress = 100, file_size = ?2, sha256 = ?3, error_code = NULL, error_message = NULL WHERE id = ?1 AND status = 'running'", params![id, size, sha256])?)
    }

    pub fn fail(&self, id: &str, status: &str, code: &str, message: &str) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        require_updated(self.conn.execute("UPDATE reports SET status = ?2, error_code = ?3, error_message = ?4 WHERE id = ?1 AND status = 'running'", params![id, status, code, message])?)
    }

    pub fn fail_with_rollback_cleanup(
        &self,
        id: &str,
        status: &str,
        code: &str,
        message: &str,
    ) -> DbResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.fail(
            id,
            status,
            &format!("{ROLLBACK_CLEANUP_PENDING}{code}"),
            message,
        )
    }

    pub fn find_by_id(&self, case_id: &str, id: &str) -> DbResult<Option<ReportRecord>> {
        Ok(self.conn.query_row(
            "SELECT id, case_id, template_id, file_name, created_by, status, progress, created_at, request_json, error_code, error_message, file_size, sha256 FROM reports WHERE case_id = ?1 AND id = ?2",
            params![case_id, id], |row| Ok(ReportRecord {
                id: row.get(0)?, case_id: row.get(1)?, template_id: row.get(2)?, file_name: row.get(3)?,
                created_by: row.get(4)?, status: row.get(5)?, progress: row.get(6)?, created_at: row.get(7)?,
                request_json: row.get(8)?, error_code: row.get(9)?, error_message: row.get(10)?, file_size: row.get(11)?, sha256: row.get(12)?,
            }),
        ).optional()?)
    }
}

fn require_updated(changes: usize) -> DbResult<()> {
    if changes == 1 {
        Ok(())
    } else {
        Err(rusqlite::Error::QueryReturnedNoRows.into())
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/repositories/report_repo.rs"]
mod tests;
