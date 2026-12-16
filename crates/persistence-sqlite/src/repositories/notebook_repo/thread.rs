use domain::NotebookEntry;
use rusqlite::params;
use serde::{Deserialize, Serialize};

use super::{row_to_notebook_entry, NotebookRepo, NOTEBOOK_ENTRY_COLUMNS};
use crate::DbResult;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct NotebookThreadKey {
    pub depth: u64,
    pub timestamp: String,
    pub id: String,
}

impl<M: crate::CaseAccessMode> NotebookRepo<'_, M> {
    pub fn get_thread_page(
        &self,
        case_id: &str,
        entry_id: &str,
        after: Option<&NotebookThreadKey>,
        limit: u32,
    ) -> DbResult<Vec<(NotebookEntry, u64)>> {
        let sql = format!(
            "WITH RECURSIVE ancestors(id, parent_id) AS (
                SELECT id, parent_id FROM notebook_entries
                WHERE id=?1 AND case_id=?2 AND status!='deleted'
                UNION
                SELECT ne.id, ne.parent_id FROM notebook_entries ne
                JOIN ancestors ON ne.id=ancestors.parent_id WHERE ne.case_id=?2
            ), thread AS (
                SELECT {NOTEBOOK_ENTRY_COLUMNS}, 0 AS depth FROM notebook_entries
                WHERE id IN (SELECT id FROM ancestors WHERE parent_id IS NULL) AND case_id=?2
                UNION ALL
                SELECT ne.{columns}, thread.depth+1 FROM notebook_entries ne
                JOIN thread ON ne.parent_id=thread.id WHERE ne.case_id=?2
            )
            SELECT {NOTEBOOK_ENTRY_COLUMNS}, depth FROM thread
            WHERE status!='deleted' AND (?3 IS NULL OR (depth, created_at, id)>(?3, ?4, ?5))
            ORDER BY depth ASC, created_at ASC, id ASC LIMIT ?6",
            columns = NOTEBOOK_ENTRY_COLUMNS.replace(", ", ", ne."),
        );
        let mut statement = self.conn.prepare(&sql)?;
        let rows = statement.query_map(
            params![
                entry_id,
                case_id,
                after.map(|key| key.depth),
                after.map(|key| key.timestamp.as_str()),
                after.map(|key| key.id.as_str()),
                limit,
            ],
            |row| Ok((row_to_notebook_entry(row)?, row.get(11)?)),
        )?;
        rows.collect::<Result<Vec<_>, _>>().map_err(Into::into)
    }
}
