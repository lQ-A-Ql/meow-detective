use persistence_sqlite::repositories::structure_run_repo::{
    RunPage, RunPageCursor, RunPageRequest, RunRecord, RunRepoResult,
};
use serde::Serialize;
use source_kernel::active_case::ActiveCase;
use transport::dto::{StructureRunPageRequestDto, MAX_STRUCTURE_RUN_PAGE_BYTES};

use super::{
    cursor::{Binding, Continuation, QueryKind, TOKEN_BYTES},
    Result, StructureRunQueryError, StructureRunQueryService,
};

pub(super) struct PageState {
    pub(super) run_id: String,
    pub(super) attempt_id: String,
    pub(super) high_water: u64,
    pub(super) query_version: String,
    binding: Binding,
    position: Option<RunPageCursor>,
}

pub(super) struct PageData<T> {
    pub(super) entries: Vec<T>,
    position: Option<RunPageCursor>,
}

impl PageState {
    pub(super) fn new(
        service: &StructureRunQueryService,
        active: &ActiveCase,
        run: &RunRecord,
        kind: QueryKind,
        request: &StructureRunPageRequestDto,
    ) -> Result<Self> {
        let binding = Binding::new(active, run, kind, request);
        let continuation = request
            .cursor
            .as_deref()
            .map(|token| service.cursors.load(token, &binding))
            .transpose()?;
        let high_water = continuation
            .as_ref()
            .map_or(run.event_sequence, |value| value.high_water);
        if high_water > run.event_sequence {
            return Err(StructureRunQueryError::SnapshotChanged);
        }
        Ok(Self {
            run_id: run.key().run_id.clone(),
            attempt_id: run.registration.owner.attempt_id.clone(),
            high_water,
            query_version: binding.version(high_water)?,
            binding,
            position: continuation.map(|value| value.position),
        })
    }

    pub(super) fn issue(
        &self,
        service: &StructureRunQueryService,
        page: &PageData<impl Serialize>,
    ) -> Result<Option<String>> {
        page.position
            .as_ref()
            .map(|position| {
                service.cursors.issue(Continuation {
                    binding: self.binding.clone(),
                    high_water: self.high_water,
                    position: position.clone(),
                })
            })
            .transpose()
    }

    fn envelope_bytes(&self, has_cursor: bool) -> Result<usize> {
        let mut value = serde_json::json!({
            "runId": self.run_id,
            "attemptId": self.attempt_id,
            "queryVersion": self.query_version,
            "eventSequence": self.high_water.to_string(),
            "entries": [],
        });
        if has_cursor {
            value["nextCursor"] = "0".repeat(TOKEN_BYTES).into();
        }
        serde_json::to_vec(&value)
            .map(|bytes| bytes.len())
            .map_err(|_| StructureRunQueryError::InvalidStoredRecord)
    }
}

pub(super) fn read<T, U: Serialize>(
    state: &PageState,
    request: &StructureRunPageRequestDto,
    mut fetch: impl FnMut(RunPageRequest) -> RunRepoResult<RunPage<T>>,
    map: impl Fn(T) -> Result<U>,
) -> Result<PageData<U>> {
    if state.envelope_bytes(false)? > request.page_bytes as usize {
        return Err(StructureRunQueryError::PageBudget);
    }
    let mut entries = Vec::new();
    let mut position = state.position.clone();
    let mut entry_bytes = 0usize;
    loop {
        // Repository cursors are opaque. Fetching one candidate preserves the
        // exact last accepted key when wire escaping fills the byte budget.
        let page = fetch(RunPageRequest {
            limit: 1,
            max_bytes: MAX_STRUCTURE_RUN_PAGE_BYTES,
            cursor: position.clone(),
        })?;
        if page.high_water != state.high_water || page.entries.len() > 1 {
            return Err(StructureRunQueryError::InvalidStoredRecord);
        }
        let Some(entry) = page.entries.into_iter().next() else {
            return Ok(PageData {
                entries,
                position: None,
            });
        };
        let entry = map(entry)?;
        let bytes = serde_json::to_vec(&entry)
            .map_err(|_| StructureRunQueryError::InvalidStoredRecord)?
            .len();
        let next_bytes = entry_bytes
            .checked_add(bytes)
            .ok_or(StructureRunQueryError::PageBudget)?;
        let total = state
            .envelope_bytes(page.next_cursor.is_some())?
            .checked_add(next_bytes)
            .and_then(|size| size.checked_add(entries.len()))
            .ok_or(StructureRunQueryError::PageBudget)?;
        if total > request.page_bytes as usize {
            if entries.is_empty() {
                return Err(StructureRunQueryError::PageBudget);
            }
            return Ok(PageData { entries, position });
        }
        entries.push(entry);
        entry_bytes = next_bytes;
        position = page.next_cursor;
        if position.is_none() || entries.len() == usize::from(request.limit) {
            return Ok(PageData { entries, position });
        }
    }
}
