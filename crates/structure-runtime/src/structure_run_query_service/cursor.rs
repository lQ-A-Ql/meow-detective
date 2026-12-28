use domain::structure::{canonical_blake3, RunKey};
use domain::structure_query::RunPageRequest;
use persistence_sqlite::repositories::RunPageCursor;
use persistence_sqlite::repositories::RunRecord;
use source_kernel::source_db::ActiveCase;

use crate::opaque_cursor::{OpaqueCursorError, OpaqueCursorStore};

use super::{Result, StructureRunQueryError};

const CAPACITY: usize = 1024;
const PREFIX: &str = "srq1.";
pub(super) const TOKEN_BYTES: usize = PREFIX.len() + 64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum QueryKind {
    Targets,
    Activities,
    Events,
}

impl QueryKind {
    pub(super) fn name(self) -> &'static str {
        match self {
            Self::Targets => "targets",
            Self::Activities => "activities",
            Self::Events => "events",
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Binding {
    key: RunKey,
    attempt_id: String,
    session_id: String,
    kind: QueryKind,
    limit: u16,
    page_bytes: u32,
    request_sha256: String,
}

impl Binding {
    pub(super) fn new(
        active: &ActiveCase,
        run: &RunRecord,
        kind: QueryKind,
        request: &RunPageRequest,
    ) -> Self {
        Self {
            key: run.key().clone(),
            attempt_id: run.registration.owner.attempt_id.clone(),
            session_id: active.session_id.clone(),
            kind,
            limit: request.limit,
            page_bytes: request.page_bytes,
            request_sha256: run.registration.request.request_sha256.clone(),
        }
    }

    pub(super) fn version(&self, high_water: u64) -> Result<String> {
        canonical_blake3(
            "structure-run-query-blake3-v1",
            &(
                &self.key,
                &self.attempt_id,
                &self.session_id,
                self.kind.name(),
                self.limit,
                self.page_bytes,
                &self.request_sha256,
                high_water,
            ),
        )
        .map_err(|_| StructureRunQueryError::InvalidStoredRecord)
    }
}

#[derive(Clone)]
pub(super) struct Continuation {
    pub(super) binding: Binding,
    pub(super) high_water: u64,
    pub(super) position: RunPageCursor,
}

pub(super) struct CursorStore(OpaqueCursorStore<Continuation>);

impl Default for CursorStore {
    fn default() -> Self {
        Self(OpaqueCursorStore::new(PREFIX, CAPACITY))
    }
}

impl CursorStore {
    pub(super) fn load(&self, token: &str, binding: &Binding) -> Result<Continuation> {
        let state = self.0.load(token).map_err(map_cursor_error)?;
        if state.binding != *binding {
            if state.binding.key == binding.key
                && state.binding.kind == binding.kind
                && (state.binding.attempt_id != binding.attempt_id
                    || state.binding.session_id != binding.session_id)
            {
                return Err(StructureRunQueryError::SnapshotChanged);
            }
            return Err(StructureRunQueryError::InvalidCursor);
        }
        Ok(state)
    }

    pub(super) fn issue(&self, state: Continuation) -> Result<String> {
        self.0.issue(state).map_err(map_cursor_error)
    }
}

fn map_cursor_error(error: OpaqueCursorError) -> StructureRunQueryError {
    match error {
        OpaqueCursorError::Invalid => StructureRunQueryError::InvalidCursor,
        OpaqueCursorError::Unavailable => StructureRunQueryError::SessionUnavailable,
    }
}
