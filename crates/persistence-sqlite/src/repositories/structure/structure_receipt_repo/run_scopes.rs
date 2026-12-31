#[cfg(feature = "test-fixtures")]
use domain::structure::{RunKey, RunOwner, SourceRevisionRef};
#[cfg(feature = "test-fixtures")]
use rusqlite::{params, Row};
use serde::{Deserialize, Serialize};

use super::StructureReceiptScope;
#[cfg(feature = "test-fixtures")]
use super::{
    query::validate_lookup, StoredStructureReceipt, StructureReceiptError, StructureReceiptRepo,
    StructureReceiptResult, MAX_STRUCTURE_RECEIPT_PAGE_BYTES, MAX_STRUCTURE_RECEIPT_PAGE_ROWS,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureReceiptRunCursor {
    case_id: String,
    receipt_id: String,
    high_water: u64,
    after_sequence: u64,
}

#[derive(Debug, Clone)]
pub struct StructureReceiptRunPageRequest {
    pub limit: u16,
    pub max_bytes: u32,
    pub cursor: Option<StructureReceiptRunCursor>,
}

impl Default for StructureReceiptRunPageRequest {
    fn default() -> Self {
        Self {
            limit: 128,
            max_bytes: 1024 * 1024,
            cursor: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructureReceiptRunPage {
    pub entries: Vec<StructureReceiptScope>,
    pub high_water: u64,
    pub next_cursor: Option<StructureReceiptRunCursor>,
}

#[cfg(feature = "test-fixtures")]
impl<M: crate::CaseAccessMode> StructureReceiptRepo<'_, M> {
    /// Lists recorded uses of one native receipt, including historical run identities.
    /// Each scope is checked against the native body; live authorization is separate.
    pub fn list_run_scopes(
        &self,
        case_id: &str,
        receipt_id: &str,
        request: StructureReceiptRunPageRequest,
    ) -> StructureReceiptResult<StructureReceiptRunPage> {
        validate_lookup(case_id, receipt_id)?;
        if !(1..=MAX_STRUCTURE_RECEIPT_PAGE_ROWS).contains(&request.limit)
            || !(1..=MAX_STRUCTURE_RECEIPT_PAGE_BYTES).contains(&request.max_bytes)
        {
            return Err(StructureReceiptError::Limit("run scope page budget"));
        }
        let transaction = self
            .conn
            .is_autocommit()
            .then(|| self.conn.unchecked_transaction())
            .transpose()?;
        let cursor = self.run_scope_cursor(case_id, receipt_id, request.cursor)?;
        let page = match self.find_body(case_id, receipt_id)? {
            Some(receipt) => {
                self.read_run_scopes(cursor, &receipt, request.limit, request.max_bytes)?
            }
            None => StructureReceiptRunPage {
                entries: Vec::new(),
                high_water: cursor.high_water,
                next_cursor: None,
            },
        };
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(page)
    }

    fn run_scope_cursor(
        &self,
        case_id: &str,
        receipt_id: &str,
        requested: Option<StructureReceiptRunCursor>,
    ) -> StructureReceiptResult<StructureReceiptRunCursor> {
        let high_water: u64 = self.conn.query_row(
            "SELECT COALESCE(MAX(sequence),0) FROM structure_receipt_runs
             WHERE case_id=?1 AND receipt_id=?2",
            params![case_id, receipt_id],
            |row| row.get(0),
        )?;
        let cursor = requested.unwrap_or_else(|| StructureReceiptRunCursor {
            case_id: case_id.into(),
            receipt_id: receipt_id.into(),
            high_water,
            after_sequence: 0,
        });
        if cursor.case_id != case_id
            || cursor.receipt_id != receipt_id
            || cursor.high_water > high_water
            || cursor.high_water > i64::MAX as u64
            || cursor.after_sequence > cursor.high_water
        {
            return Err(StructureReceiptError::InvalidCursor);
        }
        Ok(cursor)
    }

    fn read_run_scopes(
        &self,
        cursor: StructureReceiptRunCursor,
        receipt: &StoredStructureReceipt,
        limit: u16,
        max_bytes: u32,
    ) -> StructureReceiptResult<StructureReceiptRunPage> {
        let mut statement = self.conn.prepare(
            "SELECT sequence,run_id,attempt_id,owner_id,source_id,source_revision
             FROM structure_receipt_runs WHERE case_id=?1 AND receipt_id=?2
                AND sequence>?3 AND sequence<=?4 ORDER BY sequence LIMIT ?5",
        )?;
        let mut rows = statement.query(params![
            cursor.case_id,
            cursor.receipt_id,
            cursor.after_sequence,
            cursor.high_water,
            u32::from(limit) + 1,
        ])?;
        let mut page = StructureReceiptRunPage {
            entries: Vec::new(),
            high_water: cursor.high_water,
            next_cursor: None,
        };
        let mut used = 0usize;
        let mut after = cursor.after_sequence;
        while let Some(row) = rows.next()? {
            let sequence: u64 = row.get(0)?;
            let scope = run_scope(row, &cursor.case_id)?;
            scope.require_receipt(receipt)?;
            let bytes = serde_json::to_vec(&scope)
                .map_err(|_| StructureReceiptError::Invalid("run scope serialization"))?
                .len()
                + 128;
            let exceeds = bytes > (max_bytes as usize).saturating_sub(used);
            if exceeds && page.entries.is_empty() {
                return Err(StructureReceiptError::Limit(
                    "single run scope exceeds page budget",
                ));
            }
            if page.entries.len() == usize::from(limit) || exceeds {
                page.next_cursor = Some(StructureReceiptRunCursor {
                    after_sequence: after,
                    ..cursor
                });
                break;
            }
            used += bytes;
            after = sequence;
            page.entries.push(scope);
        }
        Ok(page)
    }
}

#[cfg(feature = "test-fixtures")]
fn run_scope(row: &Row<'_>, case_id: &str) -> rusqlite::Result<StructureReceiptScope> {
    Ok(StructureReceiptScope {
        owner: RunOwner {
            key: RunKey {
                case_id: case_id.into(),
                run_id: row.get(1)?,
            },
            attempt_id: row.get(2)?,
            owner_id: row.get(3)?,
        },
        source_revision: SourceRevisionRef {
            case_id: case_id.into(),
            source_id: row.get(4)?,
            revision: row.get(5)?,
        },
    })
}
