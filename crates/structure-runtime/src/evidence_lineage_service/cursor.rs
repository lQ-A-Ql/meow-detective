use std::{
    collections::{BTreeSet, VecDeque},
    num::NonZeroUsize,
    sync::Mutex,
};

use domain::evidence_lineage::{EvidenceRef, LineageSnapshot};
use lru::LruCache;
use persistence_sqlite::repositories::evidence_lineage_repo::LineagePageCursor;
use rand::{rngs::OsRng, RngCore};
use transport::dto::evidence_lineage::{EvidenceLineageEntryDto, EvidenceLineageStopReasonDto};

use super::{EvidenceLineageQueryError as Error, Result};

const CAPACITY: usize = 64;
const PREFIX: &str = "elq1.";
pub(super) const TOKEN_BYTES: usize = PREFIX.len() + 64;

#[derive(Clone)]
pub(super) struct Visit {
    pub reference: EvidenceRef,
    pub depth: u16,
    pub entered: bool,
    pub after: Option<LineagePageCursor>,
}

#[derive(Clone)]
pub(super) struct ExecutionPage {
    pub subject: EvidenceRef,
    pub after: Option<LineagePageCursor>,
}

#[derive(Clone)]
pub(super) struct Continuation {
    pub binding: String,
    pub snapshot: LineageSnapshot,
    pub pending: VecDeque<Visit>,
    pub executions: VecDeque<ExecutionPage>,
    pub buffered: VecDeque<EvidenceLineageEntryDto>,
    pub nodes: BTreeSet<String>,
    pub edges: BTreeSet<String>,
    pub facts: BTreeSet<String>,
    pub execution_subjects: BTreeSet<String>,
    pub reasons: BTreeSet<EvidenceLineageStopReasonDto>,
    pub stopped: bool,
}

impl Continuation {
    pub(super) fn new(
        binding: String,
        snapshot: LineageSnapshot,
        subject: EvidenceRef,
    ) -> Result<Self> {
        let id = subject.canonical_id().map_err(|_| Error::InvalidRequest)?;
        Ok(Self {
            binding,
            snapshot,
            pending: VecDeque::from([Visit {
                reference: subject,
                depth: 0,
                entered: false,
                after: None,
            }]),
            executions: VecDeque::new(),
            buffered: VecDeque::new(),
            nodes: BTreeSet::from([id]),
            edges: BTreeSet::new(),
            facts: BTreeSet::new(),
            execution_subjects: BTreeSet::new(),
            reasons: BTreeSet::new(),
            stopped: false,
        })
    }

    pub(super) fn has_more(&self) -> bool {
        !self.buffered.is_empty()
            || !self.stopped && (!self.pending.is_empty() || !self.executions.is_empty())
    }
}

pub(super) struct CursorStore(Mutex<LruCache<String, Continuation>>);

impl Default for CursorStore {
    fn default() -> Self {
        Self(Mutex::new(LruCache::new(
            NonZeroUsize::new(CAPACITY).expect("positive lineage cursor capacity"),
        )))
    }
}

impl CursorStore {
    pub(super) fn load(&self, token: &str, binding: &str) -> Result<Continuation> {
        if token.len() != TOKEN_BYTES
            || !token.starts_with(PREFIX)
            || !token[PREFIX.len()..]
                .bytes()
                .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
        {
            return Err(Error::InvalidCursor);
        }
        let mut cursors = self.0.lock().map_err(|_| Error::SessionUnavailable)?;
        let state = cursors.get(token).ok_or(Error::InvalidCursor)?;
        if state.binding != binding {
            return Err(Error::InvalidCursor);
        }
        Ok(state.clone())
    }

    pub(super) fn issue(&self, state: Continuation) -> Result<String> {
        let mut bytes = [0u8; 32];
        OsRng
            .try_fill_bytes(&mut bytes)
            .map_err(|_| Error::SessionUnavailable)?;
        let token = format!("{PREFIX}{}", hex::encode(bytes));
        let mut cursors = self.0.lock().map_err(|_| Error::SessionUnavailable)?;
        if cursors.contains(&token) {
            return Err(Error::SessionUnavailable);
        }
        cursors.put(token.clone(), state);
        Ok(token)
    }
}
