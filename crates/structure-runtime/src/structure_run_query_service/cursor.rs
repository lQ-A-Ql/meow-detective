use std::{num::NonZeroUsize, sync::Mutex};

use domain::structure::{canonical_identity_digest, RunKey};
use lru::LruCache;
use persistence_sqlite::repositories::structure_run_repo::{RunPageCursor, RunRecord};
use rand::{rngs::OsRng, RngCore};
use source_kernel::active_case::ActiveCase;
use transport::dto::StructureRunPageRequestDto;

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
        request: &StructureRunPageRequestDto,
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
        canonical_identity_digest(
            "structure-run-query-v1",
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

pub(super) struct CursorStore(Mutex<LruCache<String, Continuation>>);

impl Default for CursorStore {
    fn default() -> Self {
        Self(Mutex::new(LruCache::new(
            NonZeroUsize::new(CAPACITY).expect("positive cursor capacity"),
        )))
    }
}

impl CursorStore {
    pub(super) fn load(&self, token: &str, binding: &Binding) -> Result<Continuation> {
        if token.len() != TOKEN_BYTES
            || !token.starts_with(PREFIX)
            || !token[PREFIX.len()..]
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(StructureRunQueryError::InvalidCursor);
        }
        let mut cursors = self
            .0
            .lock()
            .map_err(|_| StructureRunQueryError::SessionUnavailable)?;
        let state = cursors
            .get(token)
            .ok_or(StructureRunQueryError::InvalidCursor)?;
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
        Ok(state.clone())
    }

    pub(super) fn issue(&self, state: Continuation) -> Result<String> {
        let mut nonce = [0u8; 32];
        OsRng
            .try_fill_bytes(&mut nonce)
            .map_err(|_| StructureRunQueryError::SessionUnavailable)?;
        let token = format!("{PREFIX}{}", hex::encode(nonce));
        let mut cursors = self
            .0
            .lock()
            .map_err(|_| StructureRunQueryError::SessionUnavailable)?;
        if cursors.contains(&token) {
            return Err(StructureRunQueryError::SessionUnavailable);
        }
        cursors.put(token.clone(), state);
        Ok(token)
    }
}
