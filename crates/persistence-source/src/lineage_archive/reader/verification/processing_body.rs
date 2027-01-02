use std::{
    cell::RefCell,
    rc::Rc,
    sync::{atomic::AtomicBool, OnceLock},
    time::Instant,
};

use persistence_fjall::{SourceReadSnapshot, SourceStore};
use persistence_sqlite::repositories::{
    ArchiveSeal, ArchiveWorkRunner, LineageArchiveRegistration as Registration,
};
use persistence_sqlite::DbError;

use super::super::super::{Error, Result};
use super::super::{
    cache::ReadView,
    fjall_body::{choose_body_mode, read_archive_records, BodyMode, DenseRecordReader},
    prepared_lookup::{inspect, references},
    registration::{self, RegistrationRecord},
};
use super::demand::TargetDemand;
use super::demand_outputs::CompactOutputStore;
use super::processing_merge::{HitTag, ProcStats};

pub(super) const DECODE_BATCH_ROWS: usize = 256;
pub(super) const DECODE_BATCH_BYTES: usize = 1024 * 1024;

pub(super) struct BodyState {
    reg_idx: usize,
    ordinals: Vec<u64>,
    hits: Vec<(u64, HitTag)>,
    pos: usize,
    dense: Option<(SourceReadSnapshot, DenseRecordReader)>,
}

struct PendingBody {
    ordinal: u64,
    raw: Vec<u8>,
    group_start: usize,
    group_end: usize,
}

pub(super) fn decode_registration_batch(
    seal: &ArchiveSeal,
    raw_batch: &[Vec<u8>],
    cancel: &AtomicBool,
    runner: &dyn ArchiveWorkRunner,
) -> Result<Vec<RegistrationRecord>> {
    if raw_batch.is_empty() {
        return Ok(Vec::new());
    }
    let slots: Vec<OnceLock<Result<RegistrationRecord>>> =
        (0..raw_batch.len()).map(|_| OnceLock::new()).collect();
    runner.run_indexed(raw_batch.len(), cancel, &|idx| {
        let _ = slots[idx].set(registration::decode_registration_record(
            seal,
            &raw_batch[idx],
        ));
    });
    super::super::scratch::check_cancel(cancel)?;
    let mut out = Vec::with_capacity(slots.len());
    for slot in slots {
        out.push(
            slot.into_inner()
                .ok_or(Error::Database(DbError::ReadCancelled))??,
        );
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
pub(super) fn step_bodies(
    store: &SourceStore,
    view_slot: &Rc<RefCell<Option<ReadView>>>,
    source_regs: &[Registration],
    epoch: u64,
    case: &str,
    demand: &TargetDemand,
    per_reg_hits: &mut [Vec<(u64, HitTag)>],
    reg_idx: &mut usize,
    active: &mut Option<BodyState>,
    parent_matched: &mut [bool],
    subject_matched: &mut [bool],
    outputs: &mut CompactOutputStore,
    stats: &mut ProcStats,
    cancel: &AtomicBool,
    until: Option<Instant>,
    runner: &dyn ArchiveWorkRunner,
) -> Result<bool> {
    while *reg_idx < source_regs.len() {
        if active.is_none() {
            let hits = std::mem::take(&mut per_reg_hits[*reg_idx]);
            if hits.is_empty() {
                *reg_idx += 1;
                continue;
            }
            *active = Some(open_body_state(
                store,
                &source_regs[*reg_idx],
                *reg_idx,
                epoch,
                hits,
                stats,
            )?);
        }
        let body = active.as_mut().expect("active body");
        let reg = &source_regs[body.reg_idx];
        let mut pending: Vec<PendingBody> = Vec::new();
        let mut pending_bytes = 0usize;
        let done = drive_body_source(
            store,
            view_slot,
            reg,
            case,
            demand,
            body,
            &mut pending,
            &mut pending_bytes,
            parent_matched,
            subject_matched,
            outputs,
            cancel,
            until,
            runner,
        )?;
        flush_body_batch(
            reg,
            case,
            demand,
            &body.hits,
            &mut pending,
            &mut pending_bytes,
            parent_matched,
            subject_matched,
            outputs,
            cancel,
            runner,
        )?;
        if !done {
            return Ok(false);
        }
        *active = None;
        *reg_idx += 1;
        if store.database().meta_mutation_epoch() != epoch {
            return Err(Error::ArchiveHistoryChanged);
        }
        if until.is_some_and(|end| Instant::now() >= end) {
            return Ok(false);
        }
    }
    Ok(true)
}

#[allow(clippy::too_many_arguments)]
fn drive_body_source(
    store: &SourceStore,
    view_slot: &Rc<RefCell<Option<ReadView>>>,
    reg: &Registration,
    case: &str,
    demand: &TargetDemand,
    body: &mut BodyState,
    pending: &mut Vec<PendingBody>,
    pending_bytes: &mut usize,
    parent_matched: &mut [bool],
    subject_matched: &mut [bool],
    outputs: &mut CompactOutputStore,
    cancel: &AtomicBool,
    until: Option<Instant>,
    runner: &dyn ArchiveWorkRunner,
) -> Result<bool> {
    let parallel = runner.is_parallel();
    let on_record = |ord: u64, raw: &[u8]| {
        let start = body.pos;
        while body.pos < body.hits.len() && body.hits[body.pos].0 == ord {
            body.pos += 1;
        }
        let end = body.pos;
        if reg.seal.kind == "namespace" {
            return apply_namespace_group(reg, demand, raw, &body.hits[start..end], parent_matched);
        }
        if !parallel {
            let decoded = inspect::decode_inspect_record(&reg.seal, raw)?;
            return apply_decoded_group(
                reg,
                case,
                demand,
                &decoded,
                &body.hits[start..end],
                parent_matched,
                subject_matched,
                outputs,
            );
        }
        if !pending.is_empty()
            && (pending.len() >= DECODE_BATCH_ROWS
                || pending_bytes.saturating_add(raw.len()) > DECODE_BATCH_BYTES)
        {
            flush_body_batch(
                reg,
                case,
                demand,
                &body.hits,
                pending,
                pending_bytes,
                parent_matched,
                subject_matched,
                outputs,
                cancel,
                runner,
            )?;
        }
        *pending_bytes = pending_bytes.saturating_add(raw.len());
        pending.push(PendingBody {
            ordinal: ord,
            raw: raw.to_vec(),
            group_start: start,
            group_end: end,
        });
        Ok(())
    };
    if let Some((snap, reader)) = &mut body.dense {
        reader.advance(snap, &body.ordinals, cancel, until, on_record)
    } else {
        let mut guard = view_slot.borrow_mut();
        let view = guard.get_or_insert_with(|| ReadView::new(store));
        if view.sequence_mismatch(store) {
            *view = ReadView::new(store);
        }
        read_archive_records(
            &view.snapshot,
            &reg.seal,
            &body.ordinals,
            &mut view.proof_nodes,
            cancel,
            on_record,
        )?;
        Ok(true)
    }
}

#[allow(clippy::too_many_arguments)]
fn flush_body_batch(
    reg: &Registration,
    case: &str,
    demand: &TargetDemand,
    hits: &[(u64, HitTag)],
    pending: &mut Vec<PendingBody>,
    pending_bytes: &mut usize,
    parent_matched: &mut [bool],
    subject_matched: &mut [bool],
    outputs: &mut CompactOutputStore,
    cancel: &AtomicBool,
    runner: &dyn ArchiveWorkRunner,
) -> Result<()> {
    if pending.is_empty() {
        return Ok(());
    }
    let slots: Vec<OnceLock<Result<inspect::InspectRecord>>> =
        (0..pending.len()).map(|_| OnceLock::new()).collect();
    runner.run_indexed(pending.len(), cancel, &|idx| {
        let _ = slots[idx].set(inspect::decode_inspect_record(&reg.seal, &pending[idx].raw));
    });
    super::super::scratch::check_cancel(cancel)?;
    for (entry, slot) in pending.drain(..).zip(slots) {
        let _ = entry.ordinal;
        let decoded = slot
            .into_inner()
            .ok_or(Error::Database(DbError::ReadCancelled))??;
        apply_decoded_group(
            reg,
            case,
            demand,
            &decoded,
            &hits[entry.group_start..entry.group_end],
            parent_matched,
            subject_matched,
            outputs,
        )?;
    }
    *pending_bytes = 0;
    Ok(())
}

fn open_body_state(
    store: &SourceStore,
    reg: &Registration,
    reg_idx: usize,
    epoch: u64,
    mut hits: Vec<(u64, HitTag)>,
    stats: &mut ProcStats,
) -> Result<BodyState> {
    stats.history_body_archives += 1;
    if reg.seal.kind == "namespace" {
        stats.namespace_body_archives += 1;
    }
    hits.sort_unstable();
    let mut ordinals = Vec::with_capacity(hits.len());
    for &(ord, _) in &hits {
        if ordinals.last() != Some(&ord) {
            ordinals.push(ord);
        }
    }
    let dense = if choose_body_mode(ordinals.len(), reg.seal.count) == BodyMode::Dense {
        let (cur_epoch, snap) = store.database().read_meta_snapshot();
        if cur_epoch != epoch {
            return Err(Error::ArchiveHistoryChanged);
        }
        Some((snap, DenseRecordReader::new(&reg.seal)))
    } else {
        None
    };
    Ok(BodyState {
        reg_idx,
        ordinals,
        hits,
        pos: 0,
        dense,
    })
}

fn apply_namespace_group(
    reg: &Registration,
    demand: &TargetDemand,
    raw: &[u8],
    group: &[(u64, HitTag)],
    parent_matched: &mut [bool],
) -> Result<()> {
    for &(_, tag) in group {
        let HitTag::Parent(p_idx) = tag else {
            return Err(Error::Conflict("archive reference identity"));
        };
        let expected = &demand.parents[p_idx as usize];
        let found = references::extract_namespace_file(
            &reg.seal,
            &demand.scope,
            raw,
            &expected.canonical_id,
        )?;
        if found.generation != demand.generation || found.file_entry_id != expected.file_entry_id {
            return Err(Error::Conflict("reference body"));
        }
        parent_matched[p_idx as usize] = true;
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn apply_decoded_group(
    reg: &Registration,
    case: &str,
    demand: &TargetDemand,
    decoded: &inspect::InspectRecord,
    group: &[(u64, HitTag)],
    parent_matched: &mut [bool],
    subject_matched: &mut [bool],
    outputs: &mut CompactOutputStore,
) -> Result<()> {
    for &(_, tag) in group {
        match tag {
            HitTag::Parent(p_idx) => {
                let expected = &demand.parents[p_idx as usize];
                let matched = decoded.matching_reference(case, &expected.canonical_id)?;
                if matched.kind() != domain::evidence_lineage::EvidenceKind::File
                    || matched.generation() != Some(&demand.generation)
                    || matched.local_id() != Some(expected.file_entry_id.0.as_str())
                {
                    return Err(Error::Conflict("reference body"));
                }
                parent_matched[p_idx as usize] = true;
            }
            HitTag::SubjectRef(s_idx) => {
                let expected = &demand.subjects[s_idx as usize];
                let matched = decoded.matching_reference(case, &expected.canonical_id)?;
                if matched.kind() != expected.evidence_kind()
                    || matched.generation() != Some(&demand.generation)
                    || matched.local_id() != Some(expected.local_id.as_str())
                {
                    return Err(Error::Conflict("reference body"));
                }
                subject_matched[s_idx as usize] = true;
            }
            HitTag::SubjectOut(s_idx) => {
                let expected = &demand.subjects[s_idx as usize];
                let subject = &decoded.version.definition.subject;
                if subject.canonical_id_str() != expected.canonical_id || subject.case_id() != case
                {
                    return Err(Error::Conflict("archive index identity"));
                }
                if decoded.relation.requires_input() && decoded.first_publication {
                    outputs.push(
                        s_idx,
                        &decoded.execution.subject,
                        &decoded.version.definition.fixed_inputs,
                        decoded.relation,
                        reg.sequence,
                    )?;
                }
            }
        }
    }
    Ok(())
}
