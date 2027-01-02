use std::{cmp::Ordering, sync::atomic::AtomicBool, time::Instant};

use persistence_fjall::{encode_key, KeyPart, KeyspaceName, ScanDirection, SourceReadSnapshot};
use persistence_sqlite::repositories::ArchiveSeal;

use super::super::{
    family,
    history::{cmp_encoded_id, parse_index_entry},
    index_key, storage_error, Error, Index, Result,
};
use super::scratch::check_cancel;

const SPARSE_INDEX_PAGE_LIMIT: usize = 256;
const SPARSE_INDEX_PAGE_BYTES: usize = 8 * 1024 * 1024;
const DENSE_KEY_THRESHOLD: usize = 2_048;
const DENSE_RATIO: u64 = 64;
const MAX_ENTRY_BYTES: usize = 8 * 1024 * 1024;
const YIELD_CHECK_ROWS: usize = 32;
const YIELD_CHECK_BYTES: usize = 256 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HitPolicy {
    MinOrdinal,
    MaxOrdinal,
    AllOrdinals,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum QueryMode {
    Sparse,
    Dense,
}

impl QueryMode {
    pub(super) fn as_str(self) -> &'static str {
        match self {
            Self::Sparse => "sparse",
            Self::Dense => "dense",
        }
    }
}

#[derive(Default, Clone, Copy, Debug)]
pub(super) struct IndexQueryStats {
    pub(super) mode: Option<QueryMode>,
    pub(super) scanned_entries: u64,
    pub(super) logical_bytes: u64,
    pub(super) hits: u64,
}

pub(super) fn family_prefix(scope: &str, index: Index) -> Result<Vec<u8>> {
    encode_key(family(index), &[KeyPart::Text(scope.to_owned())]).map_err(storage_error)
}

pub(super) fn sorted_unique_by_encoded_id<'a>(ids: &[&'a str]) -> Vec<&'a str> {
    let mut out = ids.to_vec();
    out.sort_unstable_by(|a, b| cmp_encoded_id(a, b));
    out.dedup();
    out
}

pub(super) fn choose_index_mode(wanted_len: usize, seal: &ArchiveSeal, index: Index) -> QueryMode {
    let estimated = if index == Index::Reference {
        seal.count.saturating_mul(3)
    } else {
        seal.count
    };
    if wanted_len > 0
        && ((wanted_len as u64).saturating_mul(DENSE_RATIO) >= estimated
            || wanted_len >= DENSE_KEY_THRESHOLD)
    {
        QueryMode::Dense
    } else {
        QueryMode::Sparse
    }
}

enum Stop {
    Yield(Vec<u8>),
    EarlyDone,
    Failed(Error),
}

pub(super) fn query_archive_index(
    snapshot: &SourceReadSnapshot,
    seal: &ArchiveSeal,
    index: Index,
    wanted: &[&str],
    policy: HitPolicy,
    cancel: &AtomicBool,
    emit: impl FnMut(usize, u64) -> Result<()>,
) -> Result<IndexQueryStats> {
    let mode = choose_index_mode(wanted.len(), seal, index);
    query_archive_index_with_mode(snapshot, seal, index, wanted, policy, mode, cancel, emit)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn query_archive_index_with_mode(
    snapshot: &SourceReadSnapshot,
    seal: &ArchiveSeal,
    index: Index,
    wanted: &[&str],
    policy: HitPolicy,
    mode: QueryMode,
    cancel: &AtomicBool,
    mut emit: impl FnMut(usize, u64) -> Result<()>,
) -> Result<IndexQueryStats> {
    if wanted.is_empty() {
        return Ok(IndexQueryStats::default());
    }
    match mode {
        QueryMode::Sparse => query_sparse(snapshot, seal, index, wanted, policy, cancel, &mut emit),
        QueryMode::Dense => query_dense(snapshot, seal, index, wanted, policy, cancel, &mut emit),
    }
}

fn query_sparse(
    snapshot: &SourceReadSnapshot,
    seal: &ArchiveSeal,
    index: Index,
    wanted: &[&str],
    policy: HitPolicy,
    cancel: &AtomicBool,
    emit: &mut impl FnMut(usize, u64) -> Result<()>,
) -> Result<IndexQueryStats> {
    let fam_prefix = family_prefix(&seal.storage_key, index)?;
    let direction = match policy {
        HitPolicy::MaxOrdinal => ScanDirection::Reverse,
        HitPolicy::MinOrdinal | HitPolicy::AllOrdinals => ScanDirection::Forward,
    };
    let page_limit = match policy {
        HitPolicy::AllOrdinals => SPARSE_INDEX_PAGE_LIMIT,
        HitPolicy::MinOrdinal | HitPolicy::MaxOrdinal => 1,
    };
    let mut stats = IndexQueryStats {
        mode: Some(QueryMode::Sparse),
        ..Default::default()
    };
    for (idx, &id) in wanted.iter().enumerate() {
        check_cancel(cancel)?;
        let prefix = index_key(&seal.storage_key, index, id, None)?;
        let mut cursor = None::<Vec<u8>>;
        loop {
            let page = snapshot
                .keyset_bounded(
                    KeyspaceName::Meta,
                    &prefix,
                    cursor.as_deref(),
                    direction,
                    page_limit,
                    SPARSE_INDEX_PAGE_BYTES,
                )
                .map_err(storage_error)?;
            for entry in &page.entries {
                stats.scanned_entries += 1;
                stats.logical_bytes = stats
                    .logical_bytes
                    .saturating_add((entry.key.len() + entry.value.len()) as u64);
                let (parsed_id, ordinal) =
                    parse_index_entry(&fam_prefix, seal.count, &entry.key, &entry.value)?;
                if parsed_id != id {
                    return Err(Error::Conflict("archive index identity"));
                }
                emit(idx, ordinal)?;
                stats.hits += 1;
            }
            if policy != HitPolicy::AllOrdinals {
                break;
            }
            match page.next_cursor {
                Some(next) if !page.entries.is_empty() => cursor = Some(next),
                _ => break,
            }
        }
    }
    Ok(stats)
}

fn query_dense(
    snapshot: &SourceReadSnapshot,
    seal: &ArchiveSeal,
    index: Index,
    wanted: &[&str],
    policy: HitPolicy,
    cancel: &AtomicBool,
    emit: &mut impl FnMut(usize, u64) -> Result<()>,
) -> Result<IndexQueryStats> {
    let mut merger = DenseIndexMerger::new(seal, index, policy)?;
    let done = merger.advance(snapshot, wanted, cancel, None, emit)?;
    debug_assert!(done);
    Ok(merger.stats)
}

/// Resumable sorted merge cursor over a single archive index family.
/// Callers must pass the same `wanted` slice (sorted by `cmp_encoded_id`) on every turn.
pub(super) struct DenseIndexMerger {
    prefix: Vec<u8>,
    count: u64,
    policy: HitPolicy,
    after: Option<Vec<u8>>,
    cursor: usize,
    pending_max: Option<(usize, u64)>,
    pub(super) stats: IndexQueryStats,
}

impl DenseIndexMerger {
    pub(super) fn new(seal: &ArchiveSeal, index: Index, policy: HitPolicy) -> Result<Self> {
        Ok(Self {
            prefix: family_prefix(&seal.storage_key, index)?,
            count: seal.count,
            policy,
            after: None,
            cursor: 0,
            pending_max: None,
            stats: IndexQueryStats {
                mode: Some(QueryMode::Dense),
                ..Default::default()
            },
        })
    }

    pub(super) fn advance(
        &mut self,
        snapshot: &SourceReadSnapshot,
        wanted: &[&str],
        cancel: &AtomicBool,
        until: Option<Instant>,
        mut emit: impl FnMut(usize, u64) -> Result<()>,
    ) -> Result<bool> {
        if self.cursor >= wanted.len() {
            self.flush_pending(&mut emit)?;
            return Ok(true);
        }
        let mut rows = 0usize;
        let mut bytes = 0usize;
        let prefix = std::mem::take(&mut self.prefix);
        let after = self.after.take();
        let outcome = snapshot.visit_prefix_from(
            KeyspaceName::Meta,
            &prefix,
            after.as_deref(),
            |error| Stop::Failed(storage_error(error)),
            |key, value| {
                check_cancel(cancel).map_err(Stop::Failed)?;
                let entry_bytes = key.len().saturating_add(value.len());
                if entry_bytes > MAX_ENTRY_BYTES {
                    return Err(Stop::Failed(Error::Limit("archive scan entry bytes")));
                }
                self.stats.scanned_entries += 1;
                self.stats.logical_bytes =
                    self.stats.logical_bytes.saturating_add(entry_bytes as u64);
                let (id, ordinal) =
                    parse_index_entry(&prefix, self.count, key, value).map_err(Stop::Failed)?;
                if self
                    .step(wanted, id, ordinal, &mut emit)
                    .map_err(Stop::Failed)?
                {
                    return Err(Stop::EarlyDone);
                }
                rows += 1;
                bytes = bytes.saturating_add(entry_bytes);
                if rows >= YIELD_CHECK_ROWS || bytes >= YIELD_CHECK_BYTES {
                    rows = 0;
                    bytes = 0;
                    if until.is_some_and(|end| Instant::now() >= end) {
                        return Err(Stop::Yield(key.to_vec()));
                    }
                }
                Ok(())
            },
        );
        self.prefix = prefix;
        match outcome {
            Ok(()) | Err(Stop::EarlyDone) => {
                self.flush_pending(&mut emit)?;
                self.after = None;
                self.cursor = wanted.len();
                Ok(true)
            }
            Err(Stop::Yield(key)) => {
                self.after = Some(key);
                Ok(false)
            }
            Err(Stop::Failed(error)) => Err(error),
        }
    }

    fn flush_pending(&mut self, emit: &mut impl FnMut(usize, u64) -> Result<()>) -> Result<()> {
        if let Some((idx, ordinal)) = self.pending_max.take() {
            emit(idx, ordinal)?;
            self.stats.hits += 1;
        }
        Ok(())
    }

    fn step(
        &mut self,
        wanted: &[&str],
        parsed_id: &str,
        ordinal: u64,
        emit: &mut impl FnMut(usize, u64) -> Result<()>,
    ) -> Result<bool> {
        while self.cursor < wanted.len() {
            match cmp_encoded_id(wanted[self.cursor], parsed_id) {
                Ordering::Less => {
                    self.flush_pending(emit)?;
                    self.cursor += 1;
                }
                Ordering::Equal => {
                    match self.policy {
                        HitPolicy::MinOrdinal => {
                            emit(self.cursor, ordinal)?;
                            self.stats.hits += 1;
                            self.cursor += 1;
                        }
                        HitPolicy::MaxOrdinal => {
                            self.pending_max = Some((self.cursor, ordinal));
                        }
                        HitPolicy::AllOrdinals => {
                            emit(self.cursor, ordinal)?;
                            self.stats.hits += 1;
                        }
                    }
                    return Ok(self.cursor >= wanted.len());
                }
                Ordering::Greater => return Ok(false),
            }
        }
        self.flush_pending(emit)?;
        Ok(true)
    }
}

/// Resumable cursor state for `SortedMergeFeed`.
#[derive(Default, Clone, Copy)]
pub(super) struct FeedCursor {
    cursor: usize,
    pending_max: Option<(usize, u64)>,
}

/// Streaming feed helper for on-the-fly index verification + merge in a single pass.
pub(super) struct SortedMergeFeed<'a> {
    policy: HitPolicy,
    wanted: &'a [&'a str],
    cursor: usize,
    pending_max: Option<(usize, u64)>,
    pub(super) hits: u64,
}

impl<'a> SortedMergeFeed<'a> {
    pub(super) fn new(wanted: &'a [&'a str], policy: HitPolicy, state: FeedCursor) -> Self {
        Self {
            policy,
            wanted,
            cursor: state.cursor,
            pending_max: state.pending_max,
            hits: 0,
        }
    }

    pub(super) fn cursor_state(&self) -> FeedCursor {
        FeedCursor {
            cursor: self.cursor,
            pending_max: self.pending_max,
        }
    }

    pub(super) fn push(
        &mut self,
        parsed_id: &str,
        ordinal: u64,
        mut emit: impl FnMut(usize, u64) -> Result<()>,
    ) -> Result<()> {
        while self.cursor < self.wanted.len() {
            match cmp_encoded_id(self.wanted[self.cursor], parsed_id) {
                Ordering::Less => {
                    self.flush(&mut emit)?;
                    self.cursor += 1;
                }
                Ordering::Equal => {
                    match self.policy {
                        HitPolicy::MinOrdinal => {
                            emit(self.cursor, ordinal)?;
                            self.hits += 1;
                            self.cursor += 1;
                        }
                        HitPolicy::MaxOrdinal => {
                            self.pending_max = Some((self.cursor, ordinal));
                        }
                        HitPolicy::AllOrdinals => {
                            emit(self.cursor, ordinal)?;
                            self.hits += 1;
                        }
                    }
                    return Ok(());
                }
                Ordering::Greater => return Ok(()),
            }
        }
        self.flush(&mut emit)
    }

    pub(super) fn finish(&mut self, mut emit: impl FnMut(usize, u64) -> Result<()>) -> Result<()> {
        self.flush(&mut emit)?;
        self.cursor = self.wanted.len();
        Ok(())
    }

    fn flush(&mut self, emit: &mut impl FnMut(usize, u64) -> Result<()>) -> Result<()> {
        if let Some((idx, ordinal)) = self.pending_max.take() {
            emit(idx, ordinal)?;
            self.hits += 1;
        }
        Ok(())
    }
}
