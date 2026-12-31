use domain::analysis_query::ImportBatchListItemDto;
use rusqlite::{params, OptionalExtension};

use super::LinuxImportSetRepo;
use crate::{CaseAccessMode, DbResult};

const SUMMARY: &str = "SELECT id, name, import_state, member_count, ready_count, failed_count
    FROM linux_import_sets WHERE case_id=?1";

fn summary(row: &rusqlite::Row<'_>) -> rusqlite::Result<ImportBatchListItemDto> {
    Ok(ImportBatchListItemDto {
        batch_id: row.get(0)?,
        name: row.get(1)?,
        state: row.get(2)?,
        member_count: row.get(3)?,
        ready_count: row.get(4)?,
        failed_count: row.get(5)?,
    })
}

impl<M: CaseAccessMode> LinuxImportSetRepo<'_, M> {
    pub fn list_batches(&self, case: &str) -> DbResult<Vec<ImportBatchListItemDto>> {
        let mut statement = self
            .conn
            .prepare_cached(&format!("{SUMMARY} ORDER BY updated_at DESC, id DESC"))?;
        let rows = statement.query_map([case], summary)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    pub fn batch(&self, case: &str, id: &str) -> DbResult<Option<ImportBatchListItemDto>> {
        Ok(self
            .conn
            .prepare_cached(&format!("{SUMMARY} AND id=?2"))?
            .query_row(params![case, id], summary)
            .optional()?)
    }
}
