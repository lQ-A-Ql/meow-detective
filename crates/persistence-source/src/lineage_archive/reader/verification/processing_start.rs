use std::{cell::RefCell, rc::Rc, sync::atomic::AtomicBool};

use persistence_fjall::{SourceReadSnapshot, SourceStore};
use persistence_sqlite::repositories::{ArchiveSeal, LineageArchiveRegistration as Registration};

use super::super::super::{
    history::{reserve_filter, HistoryKeys},
    scan::IndexVerification,
    Error, Index, Result,
};
use super::super::{
    fjall_lookup::{
        choose_index_mode, query_archive_index, DenseIndexMerger, FeedCursor, HitPolicy, QueryMode,
    },
    prepared_lookup::PreparedIndex,
    validate_seal,
    verified_cache::VerifiedIndexCache,
};
use super::demand::TargetDemand;
use super::processing_merge::{HitTag, MergeState, ProcStats, RefKey};

#[allow(clippy::too_many_arguments)]
pub(super) fn start_merge_for(
    store: &SourceStore,
    source_regs: &[Registration],
    epoch: u64,
    verified: &Rc<VerifiedIndexCache>,
    lookup: &Rc<RefCell<PreparedIndex>>,
    reg_idx: usize,
    demand: &TargetDemand,
    pending_parents: &mut Vec<u32>,
    pending_subject_refs: &mut Vec<u32>,
    subject_indices: &[u32],
    state: &mut MergeState,
    per_reg_hits: &mut [Vec<(u64, HitTag)>],
    stats: &mut ProcStats,
    cancel: &AtomicBool,
) -> Result<()> {
    let reg = &source_regs[reg_idx];
    let is_namespace = reg.seal.kind == "namespace";
    let need_refs =
        !pending_parents.is_empty() || (!is_namespace && !pending_subject_refs.is_empty());
    let need_subjects = !is_namespace && !subject_indices.is_empty();
    if !need_refs && !need_subjects {
        stats.history_archives_skipped += 1;
        return Ok(());
    }
    stats.history_archives_scanned += 1;
    let (cur_epoch, snap) = store.database().read_meta_snapshot();
    if cur_epoch != epoch {
        return Err(Error::ArchiveHistoryChanged);
    }
    if !verified.contains(epoch, &reg.seal) {
        *state = start_verifying_merge(
            reg_idx,
            reg,
            snap,
            lookup,
            demand,
            pending_parents,
            pending_subject_refs,
            subject_indices,
            is_namespace,
            need_subjects,
        )?;
        return Ok(());
    }
    let filter = verified.filter(epoch, &reg.seal);
    let ref_subjects = if is_namespace {
        &[][..]
    } else {
        pending_subject_refs.as_slice()
    };
    match run_cached_ref_query(
        &snap,
        &reg.seal,
        filter.as_deref(),
        demand,
        pending_parents,
        ref_subjects,
        cancel,
        stats,
        &mut per_reg_hits[reg_idx],
    )? {
        CachedQueryOutcome::StartDense(wanted) => {
            stats.dense_index_merges += 1;
            *state = MergeState::DenseRef {
                reg_idx,
                snapshot: snap,
                merger: DenseIndexMerger::new(&reg.seal, Index::Reference, HitPolicy::MinOrdinal)?,
                wanted,
            };
        }
        CachedQueryOutcome::Done(matched_p, matched_s) => {
            remove_matched(pending_parents, &matched_p, demand.parents.len());
            remove_matched(pending_subject_refs, &matched_s, demand.subjects.len());
            if need_subjects {
                start_subject_query(
                    snap,
                    reg,
                    demand,
                    subject_indices,
                    filter.as_deref(),
                    reg_idx,
                    state,
                    per_reg_hits,
                    stats,
                    cancel,
                )?;
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn start_verifying_merge(
    reg_idx: usize,
    reg: &Registration,
    snapshot: SourceReadSnapshot,
    lookup: &Rc<RefCell<PreparedIndex>>,
    demand: &TargetDemand,
    pending_parents: &[u32],
    pending_subject_refs: &[u32],
    subject_indices: &[u32],
    is_namespace: bool,
    need_subjects: bool,
) -> Result<MergeState> {
    validate_seal(&snapshot, &reg.seal)?;
    let filter = reserve_filter(reg.seal.count, lookup.borrow().filters_used_words());
    let ref_keys = build_ref_keys(
        demand,
        pending_parents,
        if is_namespace {
            &[]
        } else {
            pending_subject_refs
        },
    );
    let subj_keys = if need_subjects {
        subject_indices.to_vec()
    } else {
        Vec::new()
    };
    Ok(MergeState::Verifying {
        reg_idx,
        snapshot,
        verifier: Box::new(IndexVerification::default()),
        filter,
        ref_keys,
        subj_keys,
        ref_cursor: FeedCursor::default(),
        subj_cursor: FeedCursor::default(),
        local_hits: Vec::new(),
        matched_p: Vec::new(),
        matched_s: Vec::new(),
    })
}

#[allow(clippy::too_many_arguments)]
fn start_subject_query(
    snap: SourceReadSnapshot,
    reg: &Registration,
    demand: &TargetDemand,
    subject_indices: &[u32],
    filter: Option<&HistoryKeys>,
    reg_idx: usize,
    state: &mut MergeState,
    per_reg_hits: &mut [Vec<(u64, HitTag)>],
    stats: &mut ProcStats,
    cancel: &AtomicBool,
) -> Result<()> {
    let wanted = filter_subject_indices(demand, subject_indices, filter);
    if wanted.is_empty() {
        return Ok(());
    }
    if choose_index_mode(wanted.len(), &reg.seal, Index::BySubject) == QueryMode::Dense {
        stats.dense_index_merges += 1;
        *state = MergeState::DenseSubject {
            reg_idx,
            snapshot: snap,
            merger: DenseIndexMerger::new(&reg.seal, Index::BySubject, HitPolicy::AllOrdinals)?,
            wanted,
        };
    } else {
        stats.sparse_index_lookups += 1;
        let refs: Vec<&str> = wanted
            .iter()
            .map(|&i| demand.subjects[i as usize].canonical_id.as_str())
            .collect();
        query_archive_index(
            &snap,
            &reg.seal,
            Index::BySubject,
            &refs,
            HitPolicy::AllOrdinals,
            cancel,
            |w, ord| {
                per_reg_hits[reg_idx].push((ord, HitTag::SubjectOut(wanted[w])));
                Ok(())
            },
        )?;
    }
    Ok(())
}

pub(super) fn filter_subject_indices(
    demand: &TargetDemand,
    subject_indices: &[u32],
    filter: Option<&HistoryKeys>,
) -> Vec<u32> {
    subject_indices
        .iter()
        .copied()
        .filter(|&i| {
            filter.is_none_or(|f| {
                !f.excludes(Index::BySubject, &demand.subjects[i as usize].canonical_id)
            })
        })
        .collect()
}

pub(super) fn build_ref_keys(
    demand: &TargetDemand,
    parents: &[u32],
    subjects: &[u32],
) -> Vec<RefKey> {
    let mut keys: Vec<RefKey> = Vec::with_capacity(parents.len() + subjects.len());
    for &p in parents {
        keys.push(RefKey::Parent(p));
    }
    for &s in subjects {
        keys.push(RefKey::Subject(s));
    }
    keys.sort_unstable_by(|&a, &b| {
        super::super::super::history::cmp_encoded_id(demand.ref_key_str(a), demand.ref_key_str(b))
    });
    let mut out: Vec<RefKey> = Vec::with_capacity(keys.len());
    for key in keys {
        if let Some(last) = out.last_mut() {
            if demand.ref_key_str(*last) == demand.ref_key_str(key) {
                if let (RefKey::Parent(p), RefKey::Subject(s))
                | (RefKey::Subject(s), RefKey::Parent(p)) = (*last, key)
                {
                    *last = RefKey::Both(p, s);
                }
                continue;
            }
        }
        out.push(key);
    }
    out
}

pub(super) fn remove_matched(vec: &mut Vec<u32>, matched: &[u32], domain_len: usize) {
    if matched.is_empty() {
        return;
    }
    let mut bits = vec![false; domain_len];
    for &id in matched {
        bits[id as usize] = true;
    }
    vec.retain(|&id| !bits[id as usize]);
}

pub(super) enum CachedQueryOutcome {
    Done(Vec<u32>, Vec<u32>),
    StartDense(Vec<RefKey>),
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run_cached_ref_query(
    snapshot: &SourceReadSnapshot,
    seal: &ArchiveSeal,
    filter: Option<&HistoryKeys>,
    demand: &TargetDemand,
    pending_parents: &[u32],
    pending_subject_refs: &[u32],
    cancel: &AtomicBool,
    stats: &mut ProcStats,
    hits_out: &mut Vec<(u64, HitTag)>,
) -> Result<CachedQueryOutcome> {
    let wanted: Vec<RefKey> = build_ref_keys(demand, pending_parents, pending_subject_refs)
        .into_iter()
        .filter(|&k| filter.is_none_or(|f| !f.excludes(Index::Reference, demand.ref_key_str(k))))
        .collect();
    if wanted.is_empty() {
        return Ok(CachedQueryOutcome::Done(Vec::new(), Vec::new()));
    }
    if choose_index_mode(wanted.len(), seal, Index::Reference) == QueryMode::Dense {
        return Ok(CachedQueryOutcome::StartDense(wanted));
    }
    stats.sparse_index_lookups += 1;
    let refs: Vec<&str> = wanted.iter().map(|&k| demand.ref_key_str(k)).collect();
    let mut matched_p = Vec::new();
    let mut matched_s = Vec::new();
    query_archive_index(
        snapshot,
        seal,
        Index::Reference,
        &refs,
        HitPolicy::MinOrdinal,
        cancel,
        |w_idx, ord| {
            super::processing_merge::record_ref_key_hit(
                wanted[w_idx],
                ord,
                hits_out,
                &mut matched_p,
                &mut matched_s,
            );
            Ok(())
        },
    )?;
    Ok(CachedQueryOutcome::Done(matched_p, matched_s))
}
