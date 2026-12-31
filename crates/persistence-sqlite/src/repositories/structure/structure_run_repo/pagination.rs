use domain::structure::{RunKey, MAX_RUN_EVENT_SEQUENCE};
use serde::{Deserialize, Serialize};

use super::{RunRepoError, RunRepoResult, StructureRunRepo};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum QueryKind {
    Targets,
    Activities,
    Events,
    WindowOutputs,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RunPageCursor {
    key: RunKey,
    attempt_id: Option<String>,
    kind: QueryKind,
    high_water: u64,
    after_sequence: u64,
}

#[derive(Debug, Clone)]
pub struct RunPageRequest {
    pub limit: u16,
    pub max_bytes: u32,
    pub cursor: Option<RunPageCursor>,
}

impl Default for RunPageRequest {
    fn default() -> Self {
        Self {
            limit: 128,
            max_bytes: 1024 * 1024,
            cursor: None,
        }
    }
}

impl RunPageRequest {
    pub fn events_after(key: &RunKey, after_sequence: u64, high_water: u64) -> Self {
        Self {
            cursor: Some(RunPageCursor {
                key: key.clone(),
                attempt_id: None,
                kind: QueryKind::Events,
                high_water,
                after_sequence,
            }),
            ..Self::default()
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunPage<T> {
    pub entries: Vec<T>,
    pub positions: Vec<RunPageCursor>,
    pub high_water: u64,
    pub next_cursor: Option<RunPageCursor>,
}

pub(super) struct PageBuilder<T> {
    cursor: RunPageCursor,
    last_sequence: u64,
    limit: u16,
    max_bytes: usize,
    used_bytes: usize,
    entries: Vec<T>,
    positions: Vec<RunPageCursor>,
    has_more: bool,
}

impl<M: crate::CaseAccessMode> StructureRunRepo<'_, M> {
    pub(super) fn page<T>(
        &self,
        key: &RunKey,
        attempt_id: Option<&str>,
        kind: QueryKind,
        request: RunPageRequest,
    ) -> RunRepoResult<PageBuilder<T>> {
        key.validate()?;
        if request.limit == 0
            || request.limit > 512
            || request.max_bytes == 0
            || request.max_bytes > 4 * 1024 * 1024
        {
            return Err(RunRepoError::Limit("page budget"));
        }
        let high_water = self.event_high_water(key)?;
        if let Some(attempt_id) = attempt_id {
            self.get_attempt(key, attempt_id)?
                .ok_or(RunRepoError::NotFound)?;
        }
        let cursor = request.cursor.unwrap_or_else(|| RunPageCursor {
            key: key.clone(),
            attempt_id: attempt_id.map(str::to_owned),
            kind,
            high_water,
            after_sequence: 0,
        });
        if cursor.key != *key
            || cursor.attempt_id.as_deref() != attempt_id
            || cursor.kind != kind
            || cursor.high_water > high_water
            || cursor.high_water > MAX_RUN_EVENT_SEQUENCE
            || cursor.after_sequence > cursor.high_water
        {
            return Err(RunRepoError::InvalidCursor);
        }
        Ok(PageBuilder {
            last_sequence: cursor.after_sequence,
            cursor,
            limit: request.limit,
            max_bytes: request.max_bytes as usize,
            used_bytes: 0,
            entries: Vec::new(),
            positions: Vec::new(),
            has_more: false,
        })
    }
}

impl<T> PageBuilder<T> {
    pub(super) fn after(&self) -> u64 {
        self.cursor.after_sequence
    }

    pub(super) fn high_water(&self) -> u64 {
        self.cursor.high_water
    }

    pub(super) fn query_limit(&self) -> u32 {
        u32::from(self.limit) + 1
    }

    pub(super) fn push(&mut self, sequence: u64, entry: T, bytes: usize) -> RunRepoResult<bool> {
        if sequence <= self.last_sequence || sequence > self.cursor.high_water {
            return Err(RunRepoError::Invalid("page ordering"));
        }
        let bytes = bytes
            .checked_add(128)
            .ok_or(RunRepoError::Limit("page bytes"))?;
        let exceeds_bytes = bytes > self.max_bytes.saturating_sub(self.used_bytes);
        if exceeds_bytes && self.entries.is_empty() {
            return Err(RunRepoError::Limit(
                "single record exceeds page byte budget",
            ));
        }
        if self.entries.len() >= usize::from(self.limit) || exceeds_bytes {
            self.has_more = true;
            return Ok(false);
        }
        self.used_bytes += bytes;
        self.entries.push(entry);
        self.last_sequence = sequence;
        let mut position = self.cursor.clone();
        position.after_sequence = sequence;
        self.positions.push(position);
        Ok(true)
    }

    pub(super) fn finish(mut self) -> RunPage<T> {
        self.cursor.after_sequence = self.last_sequence;
        RunPage {
            entries: self.entries,
            positions: self.positions,
            high_water: self.cursor.high_water,
            next_cursor: self.has_more.then_some(self.cursor),
        }
    }
}
