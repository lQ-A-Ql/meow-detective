use rusqlite::{Connection, Params, Row};
use serde::{Deserialize, Serialize};

use super::{LineageRepoError, LineageRepoResult, MAX_LINEAGE_PAGE_BYTES, MAX_LINEAGE_PAGE_ROWS};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct LineagePageCursor {
    pub query_sha256: String,
    pub high_water: u64,
    pub after_sequence: u64,
    pub after_id: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineagePageRequest {
    pub limit: u16,
    pub max_bytes: u32,
    pub cursor: Option<LineagePageCursor>,
}

impl Default for LineagePageRequest {
    fn default() -> Self {
        Self {
            limit: 128,
            max_bytes: MAX_LINEAGE_PAGE_BYTES,
            cursor: None,
        }
    }
}

impl LineagePageRequest {
    pub(super) fn validate(&self, query_sha256: &str, high_water: u64) -> LineageRepoResult<()> {
        if self.limit == 0
            || self.limit > MAX_LINEAGE_PAGE_ROWS
            || self.max_bytes == 0
            || self.max_bytes > MAX_LINEAGE_PAGE_BYTES
        {
            return Err(LineageRepoError::Limit("page budget"));
        }
        if let Some(cursor) = &self.cursor {
            super::storage::text(&cursor.after_id)?;
            if cursor.query_sha256 != query_sha256
                || cursor.high_water != high_water
                || cursor.after_sequence == 0
                || cursor.after_sequence > high_water
            {
                return Err(LineageRepoError::InvalidCursor);
            }
        }
        Ok(())
    }

    pub(super) fn after(&self) -> (u64, &str) {
        self.cursor.as_ref().map_or((0, ""), |cursor| {
            (cursor.after_sequence, cursor.after_id.as_str())
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LineagePage<T> {
    pub items: Vec<T>,
    pub next: Option<LineagePageCursor>,
    pub high_water: u64,
}

pub(super) fn read<T>(
    conn: &Connection,
    sql: &str,
    params: impl Params,
    request: &LineagePageRequest,
    high_water: u64,
    query_sha256: String,
    decode: impl Fn(&Row<'_>) -> LineageRepoResult<T>,
) -> LineageRepoResult<LineagePage<T>> {
    request.validate(&query_sha256, high_water)?;
    let mut statement = conn.prepare(sql)?;
    let mut rows = statement.query(params)?;
    let mut items = Vec::new();
    let mut bytes = 0usize;
    let mut last = None;
    let mut has_more = false;
    while let Some(row) = rows.next()? {
        let row_bytes: u64 = row.get(2)?;
        let row_bytes =
            usize::try_from(row_bytes).map_err(|_| LineageRepoError::Limit("page row bytes"))?;
        if items.len() >= usize::from(request.limit)
            || bytes + row_bytes > request.max_bytes as usize
        {
            if items.is_empty() {
                return Err(LineageRepoError::Limit("one record exceeds page bytes"));
            }
            has_more = true;
            break;
        }
        bytes += row_bytes;
        last = Some((row.get::<_, u64>(0)?, row.get::<_, String>(1)?));
        items.push(decode(row)?);
    }
    let next = if has_more {
        last.map(|(after_sequence, after_id)| LineagePageCursor {
            query_sha256,
            high_water,
            after_sequence,
            after_id,
        })
    } else {
        None
    };
    Ok(LineagePage {
        items,
        next,
        high_water,
    })
}
