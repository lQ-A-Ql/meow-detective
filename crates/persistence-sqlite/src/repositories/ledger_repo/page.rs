use domain::LedgerScope;
use rusqlite::{params, OptionalExtension};

use super::{row_to_entry, LedgerBatch, LedgerEntry, LedgerRepo};
use crate::{repositories::ledger_batch_repo::row_to_batch, DbError, DbResult};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize)]
pub struct LedgerHead {
    pub sequence: u64,
    pub entry_hash: Option<String>,
    pub last_batch: Option<(String, u64, String)>,
}

pub struct LedgerPage {
    pub entries: Vec<LedgerEntry>,
    pub batches: Vec<LedgerBatch>,
    pub has_more_entries: bool,
    pub has_more_batches: bool,
}

impl<M: crate::CaseAccessMode> LedgerRepo<'_, M> {
    pub fn head(&self, case_id: &str) -> DbResult<LedgerHead> {
        let key = LedgerScope::Case.key(Some(case_id));
        let entry = self.conn.query_row(
            "SELECT sequence, entry_hash FROM forensic_ledger WHERE scope_key=?1 ORDER BY sequence DESC LIMIT 1",
            [&key], |row| Ok((row.get::<_, i64>(0)?, row.get::<_, String>(1)?)),
        ).optional()?;
        let last_batch = self.conn.query_row(
            "SELECT id, end_sequence, merkle_root FROM forensic_ledger_batches WHERE scope_key=?1 ORDER BY start_sequence DESC LIMIT 1",
            [&key], |row| Ok((row.get::<_, String>(0)?, row.get::<_, i64>(1)?, row.get::<_, String>(2)?)),
        ).optional()?.map(|(id, end, root)| Ok::<_, DbError>((id, sequence(end)?, root))).transpose()?;
        Ok(LedgerHead {
            sequence: entry
                .as_ref()
                .map(|(value, _)| sequence(*value))
                .transpose()?
                .unwrap_or(0),
            entry_hash: entry.map(|(_, hash)| hash),
            last_batch,
        })
    }

    pub fn page_after(
        &self,
        case_id: &str,
        entry_sequence: u64,
        batch_sequence: u64,
        limit: u32,
    ) -> DbResult<LedgerPage> {
        let key = LedgerScope::Case.key(Some(case_id));
        let mut entries = self.conn.prepare(
            "SELECT id, scope_key, case_id, audit_id, sequence, actor_id, action,
                    resource_type, resource_id, details, previous_hash, entry_hash, created_at
             FROM forensic_ledger WHERE scope_key=?1 AND sequence>?2 ORDER BY sequence ASC LIMIT ?3",
        )?.query_map(
            params![key, sql_sequence(entry_sequence)?, i64::from(limit) + 1], row_to_entry,
        )?.collect::<Result<Vec<_>, _>>()?;
        let mut batches = self.conn.prepare(
            "SELECT id, scope_key, case_id, start_sequence, end_sequence, entry_count,
                    merkle_root, head_hash, created_at
             FROM forensic_ledger_batches WHERE scope_key=?1 AND start_sequence>?2 ORDER BY start_sequence ASC LIMIT ?3",
        )?.query_map(
            params![key, sql_sequence(batch_sequence)?, i64::from(limit) + 1], row_to_batch,
        )?.collect::<Result<Vec<_>, _>>()?;
        let has_more_entries = entries.len() > limit as usize;
        let has_more_batches = batches.len() > limit as usize;
        entries.truncate(limit as usize);
        batches.truncate(limit as usize);
        Ok(LedgerPage {
            entries,
            batches,
            has_more_entries,
            has_more_batches,
        })
    }
}

fn sequence(value: i64) -> DbResult<u64> {
    u64::try_from(value).map_err(|_| DbError::System("ledger sequence is negative".into()))
}

fn sql_sequence(value: u64) -> DbResult<i64> {
    i64::try_from(value).map_err(|_| DbError::System("ledger sequence exceeds SQLite range".into()))
}
