use std::collections::{BTreeSet, VecDeque};

use domain::evidence_lineage::{EvidenceRef, LineageEntry, LineageSnapshot, LineageStopReason};
use persistence_sqlite::repositories::LineagePageCursor;

use crate::opaque_cursor::{OpaqueCursorError, OpaqueCursorStore};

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
    pub buffered: VecDeque<LineageEntry>,
    pub nodes: BTreeSet<String>,
    pub edges: BTreeSet<String>,
    pub facts: BTreeSet<String>,
    pub execution_subjects: BTreeSet<String>,
    pub reasons: BTreeSet<LineageStopReason>,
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

pub(super) struct CursorStore(OpaqueCursorStore<Continuation>);

impl Default for CursorStore {
    fn default() -> Self {
        Self(OpaqueCursorStore::new(PREFIX, CAPACITY))
    }
}

impl CursorStore {
    pub(super) fn load(&self, token: &str, binding: &str) -> Result<Continuation> {
        let state = self.0.load(token).map_err(map_cursor_error)?;
        if state.binding != binding {
            return Err(Error::InvalidCursor);
        }
        Ok(state)
    }

    pub(super) fn issue(&self, state: Continuation) -> Result<String> {
        self.0.issue(state).map_err(map_cursor_error)
    }
}

fn map_cursor_error(error: OpaqueCursorError) -> Error {
    match error {
        OpaqueCursorError::Invalid => Error::InvalidCursor,
        OpaqueCursorError::Unavailable => Error::SessionUnavailable,
    }
}
