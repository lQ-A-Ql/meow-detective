use domain::structure_query::{RunPage, RunPageRequest, RunPageSizing, MAX_RUN_PAGE_BYTES};
use persistence_sqlite::repositories::RunPage as StoredPage;
use persistence_sqlite::repositories::RunPageCursor;
use persistence_sqlite::repositories::RunPageRequest as StoredRequest;
use persistence_sqlite::repositories::RunRecord;
use persistence_sqlite::repositories::RunRepoResult;
use source_kernel::source_db::ActiveCase;

use super::{
    cursor::{Binding, Continuation, QueryKind, TOKEN_BYTES},
    Result, StructureRunQueryError as Error, StructureRunQueryService,
};

pub(super) struct PageState {
    case_id: String,
    run_id: String,
    pub(super) attempt_id: String,
    pub(super) high_water: u64,
    query_version: String,
    binding: Binding,
    position: Option<RunPageCursor>,
}

impl PageState {
    pub(super) fn new(
        service: &StructureRunQueryService,
        active: &ActiveCase,
        run: &RunRecord,
        kind: QueryKind,
        request: &RunPageRequest,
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
            return Err(Error::SnapshotChanged);
        }
        Ok(Self {
            case_id: active.meta.id.0.clone(),
            run_id: run.key().run_id.clone(),
            attempt_id: run.registration.owner.attempt_id.clone(),
            high_water,
            query_version: binding.version(high_water)?,
            binding,
            position: continuation.map(|value| value.position),
        })
    }

    pub(super) fn read<T, U>(
        &self,
        service: &StructureRunQueryService,
        request: &RunPageRequest,
        fetch: impl FnOnce(StoredRequest) -> RunRepoResult<StoredPage<T>>,
        map: impl Fn(T) -> Result<U>,
        sizing: RunPageSizing<U>,
    ) -> Result<RunPage<U>> {
        let stored = fetch(StoredRequest {
            limit: request.limit,
            max_bytes: MAX_RUN_PAGE_BYTES,
            cursor: self.position.clone(),
        })?;
        if stored.high_water != self.high_water || stored.positions.len() != stored.entries.len() {
            return Err(Error::InvalidStoredRecord);
        }
        let count = stored.entries.len();
        let more = stored.next_cursor.is_some();
        let mut page = RunPage {
            case_id: self.case_id.clone(),
            run_id: self.run_id.clone(),
            attempt_id: self.attempt_id.clone(),
            query_version: self.query_version.clone(),
            event_sequence: self.high_water,
            entries: Vec::with_capacity(count),
            next_cursor: None,
        };
        let mut bytes = 0usize;
        let mut position = self.position.clone();
        for (index, (entry, candidate)) in
            stored.entries.into_iter().zip(stored.positions).enumerate()
        {
            let entry = map(entry)?;
            let length = (sizing.entry_bytes)(&entry).map_err(|_| Error::InvalidStoredRecord)?;
            let candidate_bytes = bytes.checked_add(length).ok_or(Error::PageBudget)?;
            page.next_cursor = (index + 1 < count || more).then(|| "0".repeat(TOKEN_BYTES));
            if (sizing.response_bytes)(&page, candidate_bytes) > request.page_bytes as usize {
                if page.entries.is_empty() {
                    return Err(Error::PageBudget);
                }
                page.next_cursor = self.issue(service, position)?;
                return Ok(page);
            }
            bytes = candidate_bytes;
            position = Some(candidate);
            page.entries.push(entry);
        }
        page.next_cursor = if more {
            self.issue(service, position)?
        } else {
            None
        };
        if (sizing.response_bytes)(&page, bytes) > request.page_bytes as usize {
            return Err(Error::PageBudget);
        }
        Ok(page)
    }

    fn issue(
        &self,
        service: &StructureRunQueryService,
        position: Option<RunPageCursor>,
    ) -> Result<Option<String>> {
        position
            .map(|position| {
                service.cursors.issue(Continuation {
                    binding: self.binding.clone(),
                    high_water: self.high_water,
                    position,
                })
            })
            .transpose()
    }
}
