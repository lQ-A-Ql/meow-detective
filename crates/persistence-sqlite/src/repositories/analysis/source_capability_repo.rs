use crate::DbResult;
use rusqlite::{params, Connection};
use std::marker::PhantomData;

use crate::session::{CaseAccessMode, CaseReadAccess, CaseWriteMode, ReadOnly};

mod publication;

pub struct SourceCapabilityRepo<'a, M: CaseAccessMode = ReadOnly> {
    conn: &'a Connection,
    _mode: PhantomData<M>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SourceCapabilityRow {
    pub case_id: String,
    pub data_source_id: String,
    pub capability: String,
    pub state: String,
    pub revision: i64,
    pub progress_done: i64,
    pub progress_total: Option<i64>,
    pub phase: Option<String>,
    pub detail: Option<String>,
    pub error_code: Option<String>,
    pub derived: i64,
    pub result_source_revision: Option<i64>,
    pub result_attempt_id: Option<String>,
    pub result_owner_id: Option<String>,
    pub result_receipt_id: Option<String>,
    pub result_sha256: Option<String>,
    pub result_generation_name: Option<String>,
    pub updated_at: String,
}

impl SourceCapabilityRow {
    pub fn matches_receipt(&self, receipt: &domain::structure::SnapshotAnalysisReceipt) -> bool {
        self.derived == 0
            && self.case_id == receipt.source_revision.case_id
            && self.data_source_id == receipt.source_revision.source_id
            && self
                .result_source_revision
                .and_then(|revision| u64::try_from(revision).ok())
                == Some(receipt.source_revision.revision)
            && self.result_attempt_id.as_deref() == Some(receipt.attempt.attempt_id.as_str())
            && self.result_owner_id.as_deref() == Some(receipt.attempt.owner.as_str())
            && self.result_receipt_id.as_deref() == Some(receipt.id.as_str())
            && self.result_sha256.as_deref() == Some(receipt.output_sha256.as_str())
    }
}

impl<'a, M: CaseAccessMode> SourceCapabilityRepo<'a, M> {
    pub fn new(session: &'a (impl CaseReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_conn(crate::session::read_conn(session))
    }

    pub(crate) fn from_conn(conn: &'a Connection) -> Self {
        Self {
            conn,
            _mode: PhantomData,
        }
    }
}

impl<M: CaseWriteMode> SourceCapabilityRepo<'_, M> {
    pub fn upsert(&self, row: &SourceCapabilityRow) -> DbResult<()> {
        self.conn.execute(
            "INSERT INTO source_capability (
                case_id, data_source_id, capability, state, revision,
                progress_done, progress_total, phase, detail, error_code,
                derived, result_source_revision, result_attempt_id, result_owner_id,
                result_receipt_id, result_sha256, updated_at, result_generation_name
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)
             ON CONFLICT(case_id, data_source_id, capability) DO UPDATE SET
                state = excluded.state,
                revision = excluded.revision,
                progress_done = excluded.progress_done,
                progress_total = excluded.progress_total,
                phase = excluded.phase,
                detail = excluded.detail,
                error_code = excluded.error_code,
                derived = excluded.derived,
                result_source_revision = excluded.result_source_revision,
                result_attempt_id = excluded.result_attempt_id,
                result_owner_id = excluded.result_owner_id,
                result_receipt_id = excluded.result_receipt_id,
                result_sha256 = excluded.result_sha256,
                result_generation_name = excluded.result_generation_name,
                result_record_revision = CASE
                    WHEN source_capability.result_receipt_id IS excluded.result_receipt_id
                     AND source_capability.result_generation_name IS excluded.result_generation_name
                     AND source_capability.result_sha256 IS excluded.result_sha256
                    THEN source_capability.result_record_revision
                    ELSE NULL END,
                updated_at = excluded.updated_at",
            params![
                row.case_id,
                row.data_source_id,
                row.capability,
                row.state,
                row.revision,
                row.progress_done,
                row.progress_total,
                row.phase,
                row.detail,
                row.error_code,
                row.derived,
                row.result_source_revision,
                row.result_attempt_id,
                row.result_owner_id,
                row.result_receipt_id,
                row.result_sha256,
                row.updated_at,
                row.result_generation_name,
            ],
        )?;
        Ok(())
    }

    /// Backfill helper: insert the row only when the key is absent; never
    /// overwrites a task-confirmed or existing derived row.
    pub fn insert_if_missing(&self, row: &SourceCapabilityRow) -> DbResult<()> {
        self.conn.execute(
            "INSERT OR IGNORE INTO source_capability (
                case_id, data_source_id, capability, state, revision,
                progress_done, progress_total, phase, detail, error_code,
                derived, result_source_revision, result_attempt_id, result_owner_id,
                result_receipt_id, result_sha256, updated_at, result_generation_name
             ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18)",
            params![
                row.case_id,
                row.data_source_id,
                row.capability,
                row.state,
                row.revision,
                row.progress_done,
                row.progress_total,
                row.phase,
                row.detail,
                row.error_code,
                row.derived,
                row.result_source_revision,
                row.result_attempt_id,
                row.result_owner_id,
                row.result_receipt_id,
                row.result_sha256,
                row.updated_at,
                row.result_generation_name,
            ],
        )?;
        Ok(())
    }
}

impl<M: CaseAccessMode> SourceCapabilityRepo<'_, M> {
    pub fn get(
        &self,
        case_id: &str,
        data_source_id: &str,
        capability: &str,
    ) -> DbResult<Option<SourceCapabilityRow>> {
        let result = self.conn.query_row(
            "SELECT case_id, data_source_id, capability, state, revision,
                    progress_done, progress_total, phase, detail, error_code,
                    derived, result_source_revision, result_attempt_id, result_owner_id,
                    result_receipt_id, result_sha256, updated_at, result_generation_name
             FROM source_capability
             WHERE case_id = ?1 AND data_source_id = ?2 AND capability = ?3",
            params![case_id, data_source_id, capability],
            read_row,
        );
        match result {
            Ok(row) => Ok(Some(row)),
            Err(rusqlite::Error::QueryReturnedNoRows) => Ok(None),
            Err(error) => Err(error.into()),
        }
    }

    pub fn list_for_case(&self, case_id: &str) -> DbResult<Vec<SourceCapabilityRow>> {
        let mut statement = self.conn.prepare(
            "SELECT case_id, data_source_id, capability, state, revision,
                    progress_done, progress_total, phase, detail, error_code,
                    derived, result_source_revision, result_attempt_id, result_owner_id,
                    result_receipt_id, result_sha256, updated_at, result_generation_name
             FROM source_capability
             WHERE case_id = ?1
             ORDER BY data_source_id ASC, capability ASC",
        )?;
        let rows = statement.query_map([case_id], read_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    /// Pending and queued capability projections for this case.
    pub fn list_pending(&self, case_id: &str) -> DbResult<Vec<SourceCapabilityRow>> {
        let mut statement = self.conn.prepare(
            "SELECT case_id, data_source_id, capability, state, revision,
                    progress_done, progress_total, phase, detail, error_code,
                    derived, result_source_revision, result_attempt_id, result_owner_id,
                    result_receipt_id, result_sha256, updated_at, result_generation_name
             FROM source_capability
             WHERE case_id = ?1 AND state IN ('queued', 'pending')
             ORDER BY data_source_id ASC, capability ASC",
        )?;
        let rows = statement.query_map([case_id], read_row)?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }

    pub fn result_generations(&self, case_id: &str, source_id: &str) -> DbResult<Vec<String>> {
        let mut statement = self.conn.prepare(
            "SELECT DISTINCT result_generation_name FROM source_capability
             WHERE case_id=?1 AND data_source_id=?2 AND derived=0
                AND result_receipt_id IS NOT NULL AND result_generation_name IS NOT NULL
             ORDER BY result_generation_name",
        )?;
        let rows = statement.query_map(params![case_id, source_id], |row| row.get(0))?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }
}

fn read_row(row: &rusqlite::Row<'_>) -> rusqlite::Result<SourceCapabilityRow> {
    Ok(SourceCapabilityRow {
        case_id: row.get(0)?,
        data_source_id: row.get(1)?,
        capability: row.get(2)?,
        state: row.get(3)?,
        revision: row.get(4)?,
        progress_done: row.get(5)?,
        progress_total: row.get(6)?,
        phase: row.get(7)?,
        detail: row.get(8)?,
        error_code: row.get(9)?,
        derived: row.get(10)?,
        result_source_revision: row.get(11)?,
        result_attempt_id: row.get(12)?,
        result_owner_id: row.get(13)?,
        result_receipt_id: row.get(14)?,
        result_sha256: row.get(15)?,
        updated_at: row.get(16)?,
        result_generation_name: row.get(17)?,
    })
}
