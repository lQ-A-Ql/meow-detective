use std::{cell::RefCell, rc::Rc, sync::atomic::AtomicBool, time::Instant};

use persistence_fjall::{SourceReadSnapshot, SourceStore};
use persistence_sqlite::repositories::LineageArchiveRegistration as Registration;

use super::super::super::{Error, Result};
use super::super::{
    cache::ReadView,
    fjall_body::{choose_body_mode, read_archive_records, BodyMode, DenseRecordReader},
    prepared_lookup::{inspect, references},
};
use super::demand::TargetDemand;
use super::demand_outputs::CompactOutputStore;
use super::processing_merge::{HitTag, ProcStats};

pub(super) struct BodyState {
    reg_idx: usize,
    ordinals: Vec<u64>,
    hits: Vec<(u64, HitTag)>,
    pos: usize,
    dense: Option<(SourceReadSnapshot, DenseRecordReader)>,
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
        let done = if let Some((snap, reader)) = &mut body.dense {
            reader.advance(snap, &body.ordinals, cancel, until, |ord, raw| {
                apply_body_record(
                    reg,
                    case,
                    demand,
                    ord,
                    raw,
                    &body.hits,
                    &mut body.pos,
                    parent_matched,
                    subject_matched,
                    outputs,
                )
            })?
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
                |ord, raw| {
                    apply_body_record(
                        reg,
                        case,
                        demand,
                        ord,
                        raw,
                        &body.hits,
                        &mut body.pos,
                        parent_matched,
                        subject_matched,
                        outputs,
                    )
                },
            )?;
            true
        };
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

#[allow(clippy::too_many_arguments)]
fn apply_body_record(
    reg: &Registration,
    case: &str,
    demand: &TargetDemand,
    ordinal: u64,
    raw: &[u8],
    hits: &[(u64, HitTag)],
    pos: &mut usize,
    parent_matched: &mut [bool],
    subject_matched: &mut [bool],
    outputs: &mut CompactOutputStore,
) -> Result<()> {
    let start = *pos;
    while *pos < hits.len() && hits[*pos].0 == ordinal {
        *pos += 1;
    }
    let group = &hits[start..*pos];
    if reg.seal.kind == "namespace" {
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
            if found.generation != demand.generation
                || found.file_entry_id != expected.file_entry_id
            {
                return Err(Error::Conflict("reference body"));
            }
            parent_matched[p_idx as usize] = true;
        }
        return Ok(());
    }
    let decoded = inspect::decode_inspect_record(&reg.seal, raw)?;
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
