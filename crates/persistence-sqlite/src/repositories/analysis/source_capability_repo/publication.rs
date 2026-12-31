use rusqlite::{params, OptionalExtension};

use super::{SourceCapabilityRepo, SourceCapabilityRow};
use crate::{DbError, DbResult};

use crate::session::{CaseAccessMode, CaseWriteMode};

impl<M: CaseWriteMode> SourceCapabilityRepo<'_, M> {
    pub fn bind_record_revision(&self, row: &SourceCapabilityRow, revision: u64) -> DbResult<()> {
        let revision = i64::try_from(revision).map_err(|_| {
            DbError::System("published record revision exceeds its storage range".into())
        })?;
        let changed = self.conn.execute(
            "UPDATE source_capability SET result_record_revision=?1
             WHERE case_id=?2 AND data_source_id=?3 AND capability=?4 AND derived=0
               AND state IN ('ready','partial') AND result_receipt_id=?5
               AND result_generation_name=?6 AND result_sha256 IS ?7",
            params![
                revision,
                row.case_id,
                row.data_source_id,
                row.capability,
                row.result_receipt_id,
                row.result_generation_name,
                row.result_sha256
            ],
        )?;
        if changed != 1 {
            return Err(DbError::SourceRevisionChanged);
        }
        Ok(())
    }
}

impl<M: CaseAccessMode> SourceCapabilityRepo<'_, M> {
    pub fn published_record_revision(&self, row: &SourceCapabilityRow) -> DbResult<Option<u64>> {
        self.conn
            .query_row(
                "SELECT result_record_revision FROM source_capability
             WHERE case_id=?1 AND data_source_id=?2 AND capability=?3
               AND result_receipt_id=?4 AND result_generation_name=?5
               AND result_sha256 IS ?6 AND derived=0 AND state IN ('ready','partial')",
                params![
                    row.case_id,
                    row.data_source_id,
                    row.capability,
                    row.result_receipt_id,
                    row.result_generation_name,
                    row.result_sha256
                ],
                |row| row.get(0),
            )
            .optional()
            .map(Option::flatten)
            .map_err(Into::into)
    }
}
