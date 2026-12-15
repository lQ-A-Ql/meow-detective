use std::{
    collections::{BTreeMap, VecDeque},
    time::{Duration, Instant},
};

use domain::structure::{canonical_identity, NamespaceOrdering, SourceRevisionRef};
use persistence_source::store::SourceGenerationManifest;
use serde::{Deserialize, Serialize};

use super::NamespaceSnapshotError;

const MAX_ISSUED_CURSORS: usize = 256;

pub(super) const CURSOR_TOKEN_LENGTH: usize = "file-namespace-cursor-v1-".len() + 64;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(super) enum Position {
    Start,
    Key(Vec<u8>),
    Path { path: String, id: String },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct CursorState {
    pub position: Position,
    pub ordinal: u64,
    pub previous_page_sha256: String,
}

impl Default for CursorState {
    fn default() -> Self {
        Self {
            position: Position::Start,
            ordinal: 0,
            previous_page_sha256: "0".repeat(64),
        }
    }
}

pub(super) struct CursorBook {
    binding: String,
    expires: Option<Instant>,
    expires_unix_ms: Option<i64>,
    start: CursorState,
    issued: BTreeMap<String, (CursorState, usize)>,
    order: VecDeque<String>,
    bytes: usize,
    byte_limit: usize,
}

impl CursorBook {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn new(
        source: &SourceRevisionRef,
        manifest: &SourceGenerationManifest,
        snapshot_id: &str,
        query_sha256: &str,
        ordering: &NamespaceOrdering,
        ttl: Option<Duration>,
        byte_limit: u64,
    ) -> Result<Self, NamespaceSnapshotError> {
        if ttl.is_some_and(|ttl| ttl.is_zero()) {
            return Err(NamespaceSnapshotError::InvalidQuery);
        }
        let expires = ttl
            .map(|ttl| {
                Instant::now()
                    .checked_add(ttl)
                    .ok_or(NamespaceSnapshotError::Overflow)
            })
            .transpose()?;
        let expires_unix_ms = ttl
            .map(|ttl| {
                let ttl_ms =
                    i64::try_from(ttl.as_millis()).map_err(|_| NamespaceSnapshotError::Overflow)?;
                chrono::Utc::now()
                    .timestamp_millis()
                    .checked_add(ttl_ms)
                    .ok_or(NamespaceSnapshotError::Overflow)
            })
            .transpose()?;
        let binding = canonical_identity(
            "file-namespace-cursor-scope-v1",
            &(
                source,
                manifest,
                snapshot_id,
                query_sha256,
                ordering,
                uuid::Uuid::new_v4().to_string(),
                expires_unix_ms,
            ),
        )?;
        Ok(Self {
            binding,
            expires,
            expires_unix_ms,
            start: CursorState::default(),
            issued: BTreeMap::new(),
            order: VecDeque::new(),
            bytes: 0,
            byte_limit: usize::try_from(byte_limit)
                .map_err(|_| NamespaceSnapshotError::Overflow)?,
        })
    }

    pub(super) fn validate_time(&self) -> Result<(), NamespaceSnapshotError> {
        if self
            .expires
            .is_some_and(|expires| Instant::now() >= expires)
        {
            return Err(NamespaceSnapshotError::CursorExpired);
        }
        Ok(())
    }

    pub(super) fn resolve(
        &self,
        token: Option<&str>,
    ) -> Result<CursorState, NamespaceSnapshotError> {
        self.validate_time()?;
        match token {
            Some(token) => self
                .issued
                .get(token)
                .map(|(state, _)| state.clone())
                .ok_or(NamespaceSnapshotError::UnknownCursor),
            None => Ok(self.start.clone()),
        }
    }

    pub(super) fn receipt_binding(&self) -> (&str, Option<i64>) {
        (&self.binding, self.expires_unix_ms)
    }

    pub(super) fn resume(
        &mut self,
        binding: String,
        expires_unix_ms: Option<i64>,
        state: CursorState,
    ) -> Result<(), NamespaceSnapshotError> {
        self.expires = expires_unix_ms
            .map(|expires| {
                let remaining = expires
                    .checked_sub(chrono::Utc::now().timestamp_millis())
                    .filter(|remaining| *remaining > 0)
                    .ok_or(NamespaceSnapshotError::CursorExpired)?;
                Instant::now()
                    .checked_add(Duration::from_millis(remaining as u64))
                    .ok_or(NamespaceSnapshotError::Overflow)
            })
            .transpose()?;
        self.binding = binding;
        self.expires_unix_ms = expires_unix_ms;
        self.start = state.clone();
        self.issued.clear();
        self.order.clear();
        self.bytes = 0;
        self.issue(state)
    }

    pub(super) fn token(&self, state: &CursorState) -> Result<String, NamespaceSnapshotError> {
        Ok(canonical_identity(
            "file-namespace-cursor-v1",
            &(&self.binding, state),
        )?)
    }

    pub(super) fn issue(&mut self, state: CursorState) -> Result<(), NamespaceSnapshotError> {
        self.validate_time()?;
        let token = self.token(&state)?;
        if let Some((existing, _)) = self.issued.get(&token) {
            if existing != &state {
                return Err(NamespaceSnapshotError::InvalidCatalog);
            }
            return Ok(());
        }
        let bytes = serde_json::to_vec(&state)?.len() + token.len() * 2 + 256;
        if bytes > self.byte_limit {
            return Err(NamespaceSnapshotError::PageBytes {
                required: bytes as u64,
                limit: self.byte_limit as u64,
            });
        }
        while self.issued.len() >= MAX_ISSUED_CURSORS || self.bytes + bytes > self.byte_limit {
            let expired = self
                .order
                .pop_front()
                .expect("issued cursor order is missing");
            let (_, size) = self
                .issued
                .remove(&expired)
                .expect("issued cursor is missing");
            self.bytes -= size;
        }
        self.bytes += bytes;
        self.order.push_back(token.clone());
        self.issued.insert(token, (state, bytes));
        Ok(())
    }
}
