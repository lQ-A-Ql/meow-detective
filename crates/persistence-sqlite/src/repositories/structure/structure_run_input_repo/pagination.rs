use domain::structure::RunOwner;
use rusqlite::params;
use serde::{Deserialize, Serialize};

use super::{
    query::{decode_record, raw_record, INPUT_COLUMNS},
    RunInputRecord, StructureRunInputError, StructureRunInputRepo, StructureRunInputResult,
    MAX_RUN_INPUT_PAGE_BYTES, MAX_RUN_INPUT_PAGE_ROWS,
};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunInputCursor {
    owner: RunOwner,
    high_water: u64,
    after_sequence: u64,
}

#[derive(Debug, Clone)]
pub struct RunInputPageRequest {
    pub limit: u16,
    pub max_bytes: u32,
    pub cursor: Option<RunInputCursor>,
}

impl Default for RunInputPageRequest {
    fn default() -> Self {
        Self {
            limit: 128,
            max_bytes: 1024 * 1024,
            cursor: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunInputPage {
    pub entries: Vec<RunInputRecord>,
    pub high_water: u64,
    pub next_cursor: Option<RunInputCursor>,
}

impl<M: crate::CaseAccessMode> StructureRunInputRepo<'_, M> {
    pub fn list(
        &self,
        owner: &RunOwner,
        request: RunInputPageRequest,
    ) -> StructureRunInputResult<RunInputPage> {
        owner.validate()?;
        if !(1..=MAX_RUN_INPUT_PAGE_ROWS).contains(&request.limit)
            || !(1..=MAX_RUN_INPUT_PAGE_BYTES).contains(&request.max_bytes)
        {
            return Err(StructureRunInputError::Limit);
        }
        let cursor = self.cursor(owner, request.cursor)?;
        let mut statement = self.connection.prepare(&format!(
            "{INPUT_COLUMNS} WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND owner_id=?4
                AND sequence>?5 AND sequence<=?6 ORDER BY sequence LIMIT ?7"
        ))?;
        let mut rows = statement.query(params![
            owner.key.case_id,
            owner.key.run_id,
            owner.attempt_id,
            owner.owner_id,
            cursor.after_sequence,
            cursor.high_water,
            u32::from(request.limit) + 1,
        ])?;
        let mut page = RunInputPage {
            entries: Vec::new(),
            high_water: cursor.high_water,
            next_cursor: None,
        };
        let mut used = 0usize;
        let mut after = cursor.after_sequence;
        while let Some(row) = rows.next()? {
            let raw = raw_record(row)?;
            let record = decode_record(raw)?;
            let bytes = serde_json::to_vec(&record)?.len();
            let exceeds = bytes > (request.max_bytes as usize).saturating_sub(used);
            if page.entries.len() == usize::from(request.limit) || exceeds {
                if page.entries.is_empty() {
                    return Err(StructureRunInputError::Limit);
                }
                page.next_cursor = Some(RunInputCursor {
                    after_sequence: after,
                    ..cursor
                });
                break;
            }
            after = record.sequence;
            used += bytes;
            page.entries.push(record);
        }
        Ok(page)
    }

    fn cursor(
        &self,
        owner: &RunOwner,
        requested: Option<RunInputCursor>,
    ) -> StructureRunInputResult<RunInputCursor> {
        let high_water: u64 = self.connection.query_row(
            "SELECT COALESCE(MAX(sequence),0) FROM structure_run_inputs
             WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND owner_id=?4",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                owner.owner_id
            ],
            |row| row.get(0),
        )?;
        let cursor = requested.unwrap_or_else(|| RunInputCursor {
            owner: owner.clone(),
            high_water,
            after_sequence: 0,
        });
        if cursor.owner != *owner
            || cursor.high_water > high_water
            || cursor.high_water > i64::MAX as u64
            || cursor.after_sequence > cursor.high_water
        {
            return Err(StructureRunInputError::InvalidCursor);
        }
        Ok(cursor)
    }
}
