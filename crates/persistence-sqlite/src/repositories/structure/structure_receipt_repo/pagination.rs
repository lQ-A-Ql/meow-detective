use rusqlite::params;
use serde::{Deserialize, Serialize};

use super::{
    query::{decode_record, raw_record, RECEIPT_COLUMNS},
    StoredStructureReceipt, StructureReceiptError, StructureReceiptRepo, StructureReceiptResult,
    StructureReceiptScope, MAX_STRUCTURE_RECEIPT_PAGE_BYTES, MAX_STRUCTURE_RECEIPT_PAGE_ROWS,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct StructureReceiptCursor {
    scope: StructureReceiptScope,
    high_water: u64,
    after_sequence: u64,
}

#[derive(Debug, Clone)]
pub struct StructureReceiptPageRequest {
    pub limit: u16,
    pub max_bytes: u32,
    pub cursor: Option<StructureReceiptCursor>,
}

impl Default for StructureReceiptPageRequest {
    fn default() -> Self {
        Self {
            limit: 128,
            max_bytes: 1024 * 1024,
            cursor: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StructureReceiptPage {
    pub entries: Vec<StoredStructureReceipt>,
    pub high_water: u64,
    pub next_cursor: Option<StructureReceiptCursor>,
}

impl<M: crate::CaseAccessMode> StructureReceiptRepo<'_, M> {
    pub fn list(
        &self,
        scope: &StructureReceiptScope,
        request: StructureReceiptPageRequest,
    ) -> StructureReceiptResult<StructureReceiptPage> {
        scope.validate()?;
        if !(1..=MAX_STRUCTURE_RECEIPT_PAGE_ROWS).contains(&request.limit)
            || !(1..=MAX_STRUCTURE_RECEIPT_PAGE_BYTES).contains(&request.max_bytes)
        {
            return Err(StructureReceiptError::Limit("page budget"));
        }
        let transaction = self
            .conn
            .is_autocommit()
            .then(|| self.conn.unchecked_transaction())
            .transpose()?;
        let cursor = self.cursor(scope, request.cursor)?;
        let page = self.read_page(scope, cursor, request.limit, request.max_bytes)?;
        if let Some(transaction) = transaction {
            transaction.commit()?;
        }
        Ok(page)
    }

    fn cursor(
        &self,
        scope: &StructureReceiptScope,
        requested: Option<StructureReceiptCursor>,
    ) -> StructureReceiptResult<StructureReceiptCursor> {
        let high_water: u64 = self.conn.query_row(
            "SELECT COALESCE(MAX(sequence),0) FROM structure_receipt_runs
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND owner_id=?4
                 AND source_id=?5 AND source_revision=?6",
            params![
                scope.owner.key.case_id,
                scope.owner.key.run_id,
                scope.owner.attempt_id,
                scope.owner.owner_id,
                scope.source_revision.source_id,
                scope.source_revision.revision,
            ],
            |row| row.get(0),
        )?;
        let cursor = requested.unwrap_or_else(|| StructureReceiptCursor {
            scope: scope.clone(),
            high_water,
            after_sequence: 0,
        });
        if cursor.scope != *scope
            || cursor.high_water > high_water
            || cursor.after_sequence > cursor.high_water
            || cursor.high_water > i64::MAX as u64
        {
            return Err(StructureReceiptError::InvalidCursor);
        }
        Ok(cursor)
    }

    fn read_page(
        &self,
        scope: &StructureReceiptScope,
        cursor: StructureReceiptCursor,
        limit: u16,
        max_bytes: u32,
    ) -> StructureReceiptResult<StructureReceiptPage> {
        let mut statement = self.conn.prepare(&format!(
            "{RECEIPT_COLUMNS} WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND owner_id=?4
                AND source_id=?5 AND source_revision=?6 AND sequence>?7 AND sequence<=?8
             ORDER BY sequence LIMIT ?9"
        ))?;
        let mut rows = statement.query(params![
            scope.owner.key.case_id,
            scope.owner.key.run_id,
            scope.owner.attempt_id,
            scope.owner.owner_id,
            scope.source_revision.source_id,
            scope.source_revision.revision,
            cursor.after_sequence,
            cursor.high_water,
            u32::from(limit) + 1,
        ])?;
        let mut page = StructureReceiptPage {
            entries: Vec::new(),
            high_water: cursor.high_water,
            next_cursor: None,
        };
        let mut used = 0usize;
        let mut after = cursor.after_sequence;
        while let Some(row) = rows.next()? {
            let record = decode_record(raw_record(row)?)?;
            let bytes = record
                .bytes
                .checked_add(128)
                .ok_or(StructureReceiptError::Limit("page bytes"))?;
            let exceeds = bytes > (max_bytes as usize).saturating_sub(used);
            if exceeds && page.entries.is_empty() {
                return Err(StructureReceiptError::Limit(
                    "single receipt exceeds page budget",
                ));
            }
            if page.entries.len() == usize::from(limit) || exceeds {
                page.next_cursor = Some(StructureReceiptCursor {
                    after_sequence: after,
                    ..cursor
                });
                break;
            }
            used += bytes;
            after = record.sequence;
            page.entries.push(record.receipt);
        }
        Ok(page)
    }
}
