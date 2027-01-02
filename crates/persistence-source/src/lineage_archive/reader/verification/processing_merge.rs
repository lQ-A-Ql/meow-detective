use std::{cell::RefCell, rc::Rc, sync::atomic::AtomicBool, time::Instant};

use persistence_fjall::{SourceReadSnapshot, SourceStore};
use persistence_sqlite::repositories::LineageArchiveRegistration as Registration;

use super::super::super::{history::HistoryKeys, scan::IndexVerification, Error, Index, Result};
use super::super::{
    fjall_lookup::{DenseIndexMerger, FeedCursor, HitPolicy, SortedMergeFeed},
    prepared_lookup::PreparedIndex,
    scratch::check_cancel,
    verified_cache::VerifiedIndexCache,
};
use super::demand::TargetDemand;
use super::processing_start::{filter_subject_indices, remove_matched};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum RefKey {
    Parent(u32),
    Subject(u32),
    Both(u32, u32),
}

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum HitTag {
    Parent(u32),
    SubjectRef(u32),
    SubjectOut(u32),
}

#[derive(Default)]
pub(super) struct ProcStats {
    pub(super) raw_record_bytes: u64,
    pub(super) decoded_records: u64,
    pub(super) reused_typed_targets: bool,
    pub(super) unique_parents: usize,
    pub(super) matched_parents: usize,
    pub(super) unique_subjects: usize,
    pub(super) matched_subjects: usize,
    pub(super) history_archives_scanned: usize,
    pub(super) history_archives_skipped: usize,
    pub(super) history_body_archives: usize,
    pub(super) namespace_body_archives: usize,
    pub(super) dense_index_merges: usize,
    pub(super) sparse_index_lookups: usize,
    pub(super) scan_ns: u128,
    pub(super) merge_ns: u128,
    pub(super) body_ns: u128,
    pub(super) emit_ns: u128,
    pub(super) target_index_ns: u128,
    pub(super) max_turn_ns: u128,
}

pub(super) enum MergeState {
    Idle,
    Verifying {
        reg_idx: usize,
        snapshot: SourceReadSnapshot,
        verifier: Box<IndexVerification>,
        filter: Option<HistoryKeys>,
        ref_keys: Vec<RefKey>,
        subj_keys: Vec<u32>,
        ref_cursor: FeedCursor,
        subj_cursor: FeedCursor,
        local_hits: Vec<(u64, HitTag)>,
        matched_p: Vec<u32>,
        matched_s: Vec<u32>,
    },
    DenseRef {
        reg_idx: usize,
        snapshot: SourceReadSnapshot,
        merger: DenseIndexMerger,
        wanted: Vec<RefKey>,
    },
    DenseSubject {
        reg_idx: usize,
        snapshot: SourceReadSnapshot,
        merger: DenseIndexMerger,
        wanted: Vec<u32>,
    },
}

#[allow(clippy::too_many_arguments)]
pub(super) fn advance_merge_state(
    state: &mut MergeState,
    store: &SourceStore,
    source_regs: &[Registration],
    epoch: u64,
    verified: &Rc<VerifiedIndexCache>,
    lookup: &Rc<RefCell<PreparedIndex>>,
    demand: &TargetDemand,
    pending_parents: &mut Vec<u32>,
    pending_subject_refs: &mut Vec<u32>,
    subject_indices: &[u32],
    per_reg_hits: &mut [Vec<(u64, HitTag)>],
    stats: &mut ProcStats,
    cancel: &AtomicBool,
    until: Option<Instant>,
) -> Result<bool> {
    match state {
        MergeState::Idle => Ok(true),
        MergeState::Verifying { .. } => advance_verifying_state(
            state,
            source_regs,
            epoch,
            verified,
            lookup,
            demand,
            pending_parents,
            pending_subject_refs,
            per_reg_hits,
            stats,
            cancel,
            until,
        ),
        MergeState::DenseRef { .. } => advance_dense_ref_state(
            state,
            source_regs,
            epoch,
            verified,
            demand,
            pending_parents,
            pending_subject_refs,
            subject_indices,
            per_reg_hits,
            store,
            cancel,
            until,
        ),
        MergeState::DenseSubject {
            reg_idx,
            snapshot,
            merger,
            wanted,
        } => {
            let idx = *reg_idx;
            let refs: Vec<&str> = wanted
                .iter()
                .map(|&i| demand.subjects[i as usize].canonical_id.as_str())
                .collect();
            let done = merger.advance(snapshot, &refs, cancel, until, |w_idx, ord| {
                per_reg_hits[idx].push((ord, HitTag::SubjectOut(wanted[w_idx])));
                Ok(())
            })?;
            if done {
                *state = MergeState::Idle;
            }
            Ok(done)
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn advance_verifying_state(
    state: &mut MergeState,
    source_regs: &[Registration],
    epoch: u64,
    verified: &Rc<VerifiedIndexCache>,
    lookup: &Rc<RefCell<PreparedIndex>>,
    demand: &TargetDemand,
    pending_parents: &mut Vec<u32>,
    pending_subject_refs: &mut Vec<u32>,
    per_reg_hits: &mut [Vec<(u64, HitTag)>],
    stats: &mut ProcStats,
    cancel: &AtomicBool,
    until: Option<Instant>,
) -> Result<bool> {
    let MergeState::Verifying {
        reg_idx,
        snapshot,
        verifier,
        filter,
        ref_keys,
        subj_keys,
        ref_cursor,
        subj_cursor,
        local_hits,
        matched_p,
        matched_s,
    } = state
    else {
        unreachable!();
    };
    let idx = *reg_idx;
    let reg = &source_regs[idx];
    let is_namespace = reg.seal.kind == "namespace";
    let ref_slices: Vec<&str> = ref_keys.iter().map(|&k| demand.ref_key_str(k)).collect();
    let subj_slices: Vec<&str> = subj_keys
        .iter()
        .map(|&i| demand.subjects[i as usize].canonical_id.as_str())
        .collect();
    let mut ref_feed = SortedMergeFeed::new(&ref_slices, HitPolicy::MinOrdinal, *ref_cursor);
    let mut subj_feed = SortedMergeFeed::new(&subj_slices, HitPolicy::AllOrdinals, *subj_cursor);
    let check = || check_cancel(cancel);
    let digest = verifier.advance_digest_with(
        snapshot,
        &reg.seal.storage_key,
        reg.seal.count,
        until,
        &check,
        |index, id, ord| {
            handle_verifying_entry(
                index,
                id,
                ord,
                is_namespace,
                filter,
                ref_keys,
                subj_keys,
                &mut ref_feed,
                &mut subj_feed,
                local_hits,
                matched_p,
                matched_s,
            )
        },
    )?;
    *ref_cursor = ref_feed.cursor_state();
    *subj_cursor = subj_feed.cursor_state();
    let Some(digest) = digest else {
        return Ok(false);
    };
    finish_verifying_state(
        idx,
        reg,
        digest,
        ref_feed,
        subj_feed,
        ref_keys,
        subj_keys,
        epoch,
        verified,
        lookup,
        demand,
        pending_parents,
        pending_subject_refs,
        filter,
        local_hits,
        matched_p,
        matched_s,
        per_reg_hits,
        stats,
    )?;
    *state = MergeState::Idle;
    Ok(true)
}

#[allow(clippy::too_many_arguments)]
fn handle_verifying_entry(
    index: Index,
    id: &str,
    ord: u64,
    is_namespace: bool,
    filter: &mut Option<HistoryKeys>,
    ref_keys: &[RefKey],
    subj_keys: &[u32],
    ref_feed: &mut SortedMergeFeed<'_>,
    subj_feed: &mut SortedMergeFeed<'_>,
    local_hits: &mut Vec<(u64, HitTag)>,
    matched_p: &mut Vec<u32>,
    matched_s: &mut Vec<u32>,
) -> Result<()> {
    if is_namespace && index == Index::BySubject {
        return Ok(());
    }
    if let Some(f) = filter.as_mut() {
        if matches!(
            index,
            Index::Version | Index::Head | Index::Reference | Index::BySubject
        ) {
            f.remember(index, id);
        }
    }
    if index == Index::Reference && !ref_keys.is_empty() {
        ref_feed.push(id, ord, |w_idx, o| {
            record_ref_key_hit(ref_keys[w_idx], o, local_hits, matched_p, matched_s);
            Ok(())
        })?;
    } else if !is_namespace && index == Index::BySubject && !subj_keys.is_empty() {
        subj_feed.push(id, ord, |w_idx, o| {
            local_hits.push((o, HitTag::SubjectOut(subj_keys[w_idx])));
            Ok(())
        })?;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn finish_verifying_state(
    idx: usize,
    reg: &Registration,
    digest: String,
    mut ref_feed: SortedMergeFeed<'_>,
    mut subj_feed: SortedMergeFeed<'_>,
    ref_keys: &[RefKey],
    subj_keys: &[u32],
    epoch: u64,
    verified: &Rc<VerifiedIndexCache>,
    lookup: &Rc<RefCell<PreparedIndex>>,
    demand: &TargetDemand,
    pending_parents: &mut Vec<u32>,
    pending_subject_refs: &mut Vec<u32>,
    filter: &mut Option<HistoryKeys>,
    local_hits: &mut Vec<(u64, HitTag)>,
    matched_p: &mut Vec<u32>,
    matched_s: &mut Vec<u32>,
    per_reg_hits: &mut [Vec<(u64, HitTag)>],
    stats: &mut ProcStats,
) -> Result<()> {
    ref_feed.finish(|w_idx, o| {
        record_ref_key_hit(ref_keys[w_idx], o, local_hits, matched_p, matched_s);
        Ok(())
    })?;
    subj_feed.finish(|w_idx, o| {
        local_hits.push((o, HitTag::SubjectOut(subj_keys[w_idx])));
        Ok(())
    })?;
    if digest != reg.seal.index_digest {
        return Err(Error::Conflict("archive lookup index"));
    }
    stats.dense_index_merges += 1;
    per_reg_hits[idx].extend(std::mem::take(local_hits));
    remove_matched(pending_parents, matched_p, demand.parents.len());
    remove_matched(pending_subject_refs, matched_s, demand.subjects.len());
    let rc_filter = filter.take().map(Rc::new);
    verified.record(epoch, &reg.seal, rc_filter.clone());
    // scanned_references=false because HistoricalReferenceKeys is not updated here.
    lookup
        .borrow_mut()
        .insert_verified_slot(epoch, reg.seal.clone(), rc_filter, false)
}

#[allow(clippy::too_many_arguments)]
fn advance_dense_ref_state(
    state: &mut MergeState,
    source_regs: &[Registration],
    epoch: u64,
    verified: &Rc<VerifiedIndexCache>,
    demand: &TargetDemand,
    pending_parents: &mut Vec<u32>,
    pending_subject_refs: &mut Vec<u32>,
    subject_indices: &[u32],
    per_reg_hits: &mut [Vec<(u64, HitTag)>],
    store: &SourceStore,
    cancel: &AtomicBool,
    until: Option<Instant>,
) -> Result<bool> {
    let MergeState::DenseRef {
        reg_idx,
        snapshot,
        merger,
        wanted,
    } = state
    else {
        unreachable!();
    };
    let idx = *reg_idx;
    let refs: Vec<&str> = wanted.iter().map(|&k| demand.ref_key_str(k)).collect();
    let mut matched_p = Vec::new();
    let mut matched_s = Vec::new();
    let done = merger.advance(snapshot, &refs, cancel, until, |w_idx, ord| {
        record_ref_key_hit(
            wanted[w_idx],
            ord,
            &mut per_reg_hits[idx],
            &mut matched_p,
            &mut matched_s,
        );
        Ok(())
    })?;
    remove_matched(pending_parents, &matched_p, demand.parents.len());
    remove_matched(pending_subject_refs, &matched_s, demand.subjects.len());
    if !done {
        return Ok(false);
    }
    let reg = &source_regs[idx];
    if reg.seal.kind == "native-processing" && !subject_indices.is_empty() {
        let filter = verified.filter(epoch, &reg.seal);
        let subj_wanted = filter_subject_indices(demand, subject_indices, filter.as_deref());
        if !subj_wanted.is_empty() {
            let (cur_epoch, next_snap) = store.database().read_meta_snapshot();
            if cur_epoch != epoch {
                return Err(Error::ArchiveHistoryChanged);
            }
            *state = MergeState::DenseSubject {
                reg_idx: idx,
                snapshot: next_snap,
                merger: DenseIndexMerger::new(&reg.seal, Index::BySubject, HitPolicy::AllOrdinals)?,
                wanted: subj_wanted,
            };
            return Ok(false);
        }
    }
    *state = MergeState::Idle;
    Ok(true)
}

pub(super) fn emit_trace(
    seal: &persistence_sqlite::repositories::ArchiveSeal,
    reused_target_indexes: bool,
    overflow_spill_bytes: u64,
    s: &ProcStats,
) {
    tracing::trace!(
        target: "meow_import_postprocess", stage = "lineageArchiveVerifyDetail",
        kind = %seal.kind, mode = "demand_driven",
        reused_indexes = reused_target_indexes, reused_typed_targets = s.reused_typed_targets,
        facts = seal.count, raw_record_bytes = s.raw_record_bytes,
        decoded_records = s.decoded_records, unique_parents = s.unique_parents,
        matched_parents = s.matched_parents, unique_subjects = s.unique_subjects,
        matched_subjects = s.matched_subjects, history_archives_scanned = s.history_archives_scanned,
        history_archives_skipped = s.history_archives_skipped,
        history_body_archives = s.history_body_archives,
        namespace_body_archives = s.namespace_body_archives,
        dense_index_merges = s.dense_index_merges, sparse_index_lookups = s.sparse_index_lookups,
        overflow_spill_bytes, record_scan_and_proof_ns = s.scan_ns as u64,
        merge_ns = s.merge_ns as u64, body_ns = s.body_ns as u64,
        emit_ns = s.emit_ns as u64, index_scan_ns = s.target_index_ns as u64,
        max_turn_ns = s.max_turn_ns as u64,
        "verified native-processing archive via direct Fjall demand merge"
    );
}

pub(super) fn record_ref_key_hit(
    key: RefKey,
    ordinal: u64,
    out: &mut Vec<(u64, HitTag)>,
    matched_p: &mut Vec<u32>,
    matched_s: &mut Vec<u32>,
) {
    match key {
        RefKey::Parent(p_idx) => {
            matched_p.push(p_idx);
            out.push((ordinal, HitTag::Parent(p_idx)));
        }
        RefKey::Subject(s_idx) => {
            matched_s.push(s_idx);
            out.push((ordinal, HitTag::SubjectRef(s_idx)));
        }
        RefKey::Both(p_idx, s_idx) => {
            matched_p.push(p_idx);
            matched_s.push(s_idx);
            out.push((ordinal, HitTag::Parent(p_idx)));
            out.push((ordinal, HitTag::SubjectRef(s_idx)));
        }
    }
}
