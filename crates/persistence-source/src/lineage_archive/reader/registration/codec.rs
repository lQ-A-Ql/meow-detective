use std::collections::HashSet;

use domain::evidence_lineage::{AssertionIdentity, EvidenceKind, EvidenceRef, GenerationRef};
use domain::{ArtifactId, FileEntryId, TimelineEventId};

use super::super::binary::{
    relation_from_byte, relation_to_byte, take_bytes, take_str, take_u16, take_u32, take_u64,
    take_u8, write_bytes, write_str,
};
use super::batch::{DictEntry, DictOutput, DictRow, RegistrationBatchFrame};
use super::replay::InMemoryBatchFrame;
use super::{budget, Error, Result, REGISTRATION_BATCH_ROWS};

const FRAME_VERSION: u8 = 1;
const MAX_OUTPUTS_PER_SUBJECT: usize = 4096;
const SPILL_CTX: &str = "archive registration spill";
const LIMIT_CTX: &str = "archive registration row";

pub(super) fn encode_frame(out: &mut Vec<u8>, frame: &RegistrationBatchFrame) -> Result<()> {
    out.clear();
    let dict_len =
        u32::try_from(frame.dict.len()).map_err(|_| Error::Limit("archive registration dict"))?;
    let row_count =
        u32::try_from(frame.rows.len()).map_err(|_| Error::Limit("archive registration row"))?;
    out.push(FRAME_VERSION);
    out.extend_from_slice(&dict_len.to_le_bytes());
    out.extend_from_slice(&row_count.to_le_bytes());
    for entry in &frame.dict {
        encode_dict_entry(out, entry)?;
    }
    for row in &frame.rows {
        encode_row(out, row)?;
    }
    Ok(())
}

pub(super) fn encode_in_memory_frame(
    out: &mut Vec<u8>,
    frame: &InMemoryBatchFrame,
    generation: &GenerationRef,
) -> Result<()> {
    out.clear();
    let dict_len =
        u32::try_from(frame.dict.len()).map_err(|_| Error::Limit("archive registration dict"))?;
    let row_count =
        u32::try_from(frame.rows.len()).map_err(|_| Error::Limit("archive registration row"))?;
    out.push(FRAME_VERSION);
    out.extend_from_slice(&dict_len.to_le_bytes());
    out.extend_from_slice(&row_count.to_le_bytes());
    for entry in &frame.dict {
        encode_dict_entry(out, &DictEntry::from_ref(generation, entry))?;
    }
    for row in &frame.rows {
        encode_row(out, row)?;
    }
    Ok(())
}

fn encode_dict_entry(out: &mut Vec<u8>, entry: &DictEntry) -> Result<()> {
    match entry {
        DictEntry::File(id) => {
            out.push(0);
            write_str(out, id, LIMIT_CTX)
        }
        DictEntry::Artifact(id) => {
            out.push(1);
            write_str(out, id, LIMIT_CTX)
        }
        DictEntry::Timeline(id) => {
            out.push(2);
            write_str(out, id, LIMIT_CTX)
        }
        DictEntry::Source => {
            out.push(3);
            Ok(())
        }
        DictEntry::Assertion(key, ver) => {
            out.push(4);
            write_str(out, key, LIMIT_CTX)?;
            write_str(out, ver, LIMIT_CTX)
        }
        DictEntry::Other(reference) => {
            out.push(5);
            write_bytes(out, &serde_json::to_vec(reference)?, LIMIT_CTX)
        }
    }
}

fn encode_row(out: &mut Vec<u8>, row: &DictRow) -> Result<()> {
    out.extend_from_slice(&row.exec_idx.to_le_bytes());
    out.extend_from_slice(&row.subject_idx.to_le_bytes());
    let inputs_len =
        u16::try_from(row.inputs.len()).map_err(|_| Error::Limit("archive fixed inputs"))?;
    out.extend_from_slice(&inputs_len.to_le_bytes());
    for &idx in &row.inputs {
        out.extend_from_slice(&idx.to_le_bytes());
    }
    for &flag in &row.historical_parents {
        out.push(u8::from(flag));
    }
    match &row.outputs {
        None => out.push(0),
        Some(outputs) => {
            out.push(1);
            let out_len = u16::try_from(outputs.len())
                .map_err(|_| Error::Limit("availability references"))?;
            out.extend_from_slice(&out_len.to_le_bytes());
            for prior in outputs {
                out.extend_from_slice(&prior.assertion_idx.to_le_bytes());
                out.push(relation_to_byte(prior.relation));
                out.extend_from_slice(&prior.ledger_sequence.to_le_bytes());
                match &prior.inputs {
                    None => out.push(1),
                    Some(inputs) => {
                        out.push(0);
                        let len = u16::try_from(inputs.len())
                            .map_err(|_| Error::Limit("archive fixed inputs"))?;
                        out.extend_from_slice(&len.to_le_bytes());
                        for &idx in inputs {
                            out.extend_from_slice(&idx.to_le_bytes());
                        }
                    }
                }
            }
        }
    }
    Ok(())
}

pub(super) fn decode_frame(bytes: &[u8], generation: &GenerationRef) -> Result<InMemoryBatchFrame> {
    let mut cursor = bytes;
    if take_u8(&mut cursor, SPILL_CTX)? != FRAME_VERSION {
        return Err(Error::Conflict(SPILL_CTX));
    }
    let dict_len = take_u32(&mut cursor, SPILL_CTX)? as usize;
    let row_count = take_u32(&mut cursor, SPILL_CTX)? as usize;
    if row_count == 0 || row_count > REGISTRATION_BATCH_ROWS {
        return Err(Error::Conflict("archive registration row"));
    }
    let mut expanded = 0usize;
    let (dict, dict_costs, _dict_bytes) =
        decode_dict(&mut cursor, dict_len, generation, &mut expanded)?;
    let mut rows = Vec::with_capacity(row_count);
    for _ in 0..row_count {
        let (row, _row_mem, _uses) = decode_row(&mut cursor, &dict, &dict_costs, &mut expanded)?;
        rows.push(row);
    }
    if !cursor.is_empty() {
        return Err(Error::Conflict(SPILL_CTX));
    }
    Ok(InMemoryBatchFrame { dict, rows })
}

fn decode_dict(
    cursor: &mut &[u8],
    dict_len: usize,
    generation: &GenerationRef,
    expanded: &mut usize,
) -> Result<(Vec<EvidenceRef>, Vec<usize>, usize)> {
    let mut dict = Vec::with_capacity(dict_len.min(REGISTRATION_BATCH_ROWS * 4));
    let mut costs = Vec::with_capacity(dict_len.min(REGISTRATION_BATCH_ROWS * 4));
    let mut seen = HashSet::with_capacity(dict_len.min(REGISTRATION_BATCH_ROWS * 4));
    let mut dict_bytes = 0usize;
    for _ in 0..dict_len {
        let reference = decode_ref(cursor, generation)?;
        if !seen.insert(reference.canonical_id_str().to_owned()) {
            return Err(Error::Conflict("archive registration dictionary duplicate"));
        }
        let cost = budget::reference(&reference);
        budget::charge(expanded, cost)?;
        dict_bytes = dict_bytes.saturating_add(cost);
        costs.push(cost);
        dict.push(reference);
    }
    Ok((dict, costs, dict_bytes))
}

fn decode_ref(cursor: &mut &[u8], generation: &GenerationRef) -> Result<EvidenceRef> {
    Ok(match take_u8(cursor, SPILL_CTX)? {
        0 => EvidenceRef::file(
            generation.clone(),
            FileEntryId(take_str(cursor, SPILL_CTX)?),
        )?,
        1 => EvidenceRef::artifact(generation.clone(), ArtifactId(take_str(cursor, SPILL_CTX)?))?,
        2 => EvidenceRef::timeline(
            generation.clone(),
            TimelineEventId(take_str(cursor, SPILL_CTX)?),
        )?,
        3 => EvidenceRef::source_revision(generation.source_revision().clone())?,
        4 => {
            let key = take_str(cursor, SPILL_CTX)?;
            let ver = take_str(cursor, SPILL_CTX)?;
            EvidenceRef::assertion(AssertionIdentity::new(generation.case_id(), key, ver)?)?
        }
        5 => {
            let len = take_u32(cursor, SPILL_CTX)? as usize;
            let raw = take_bytes(cursor, len, SPILL_CTX)?;
            serde_json::from_slice(raw)?
        }
        _ => return Err(Error::Conflict(SPILL_CTX)),
    })
}

fn check_dict_idx(dict: &[EvidenceRef], idx: u32) -> Result<&EvidenceRef> {
    dict.get(idx as usize)
        .ok_or(Error::Conflict("archive registration dictionary bounds"))
}

fn decode_row(
    cursor: &mut &[u8],
    dict: &[EvidenceRef],
    dict_costs: &[usize],
    expanded: &mut usize,
) -> Result<(DictRow, usize, u64)> {
    let exec_idx = take_u32(cursor, SPILL_CTX)?;
    let _ = check_dict_idx(dict, exec_idx)?;
    let subject_idx = take_u32(cursor, SPILL_CTX)?;
    let subject = check_dict_idx(dict, subject_idx)?;
    if !matches!(
        subject.kind(),
        EvidenceKind::Artifact | EvidenceKind::Timeline
    ) {
        return Err(Error::Binding("processing archive evidence"));
    }
    let inputs_len = take_u16(cursor, SPILL_CTX)? as usize;
    let mut inputs = Vec::with_capacity(inputs_len);
    let mut inputs_cost = 0usize;
    for _ in 0..inputs_len {
        let idx = take_u32(cursor, SPILL_CTX)?;
        let _ = check_dict_idx(dict, idx)?;
        inputs_cost = inputs_cost.saturating_add(dict_costs[idx as usize]);
        inputs.push(idx);
    }
    let mut historical_parents = Vec::with_capacity(inputs_len);
    for _ in 0..inputs_len {
        match take_u8(cursor, SPILL_CTX)? {
            0 => historical_parents.push(false),
            1 => historical_parents.push(true),
            _ => return Err(Error::Conflict(SPILL_CTX)),
        }
    }
    let row_expanded = dict_costs[exec_idx as usize]
        .saturating_add(dict_costs[subject_idx as usize])
        .saturating_add(inputs_cost)
        .saturating_add(inputs_len);
    budget::charge(expanded, row_expanded)?;
    let mut raw_uses = 2u64 + inputs_len as u64;
    let mut row_mem =
        size_of::<DictRow>() + inputs_len.saturating_mul(size_of::<u32>()) + inputs_len;
    let outputs = match take_u8(cursor, SPILL_CTX)? {
        0 => None,
        1 => {
            let (out, mem, uses) = decode_outputs(
                cursor,
                dict,
                dict_costs,
                subject_idx,
                inputs_len,
                inputs_cost,
                expanded,
            )?;
            row_mem = row_mem.saturating_add(mem);
            raw_uses = raw_uses.saturating_add(uses);
            Some(out)
        }
        _ => return Err(Error::Conflict(SPILL_CTX)),
    };
    Ok((
        DictRow {
            exec_idx,
            subject_idx,
            inputs,
            historical_parents,
            outputs,
        },
        row_mem,
        raw_uses,
    ))
}

fn decode_outputs(
    cursor: &mut &[u8],
    dict: &[EvidenceRef],
    dict_costs: &[usize],
    subject_idx: u32,
    row_inputs_len: usize,
    row_inputs_cost: usize,
    expanded: &mut usize,
) -> Result<(Vec<DictOutput>, usize, u64)> {
    let out_len = take_u16(cursor, SPILL_CTX)? as usize;
    if out_len > MAX_OUTPUTS_PER_SUBJECT {
        return Err(Error::Limit("availability references"));
    }
    let mut outputs = Vec::with_capacity(out_len);
    let mut mem = out_len.saturating_mul(size_of::<DictOutput>());
    let mut uses = 0u64;
    let output_base = size_of::<persistence_sqlite::repositories::ArchivedOutputAssertion>()
        .saturating_sub(2 * size_of::<EvidenceRef>())
        .saturating_add(dict_costs[subject_idx as usize]);
    for _ in 0..out_len {
        let assertion_idx = take_u32(cursor, SPILL_CTX)?;
        let _ = check_dict_idx(dict, assertion_idx)?;
        let relation = relation_from_byte(take_u8(cursor, SPILL_CTX)?, SPILL_CTX)?;
        let ledger_sequence = take_u64(cursor, SPILL_CTX)?;
        let (inputs, out_inputs_cost) = match take_u8(cursor, SPILL_CTX)? {
            1 => {
                uses += 2 + row_inputs_len as u64;
                (None, row_inputs_cost)
            }
            0 => {
                let len = take_u16(cursor, SPILL_CTX)? as usize;
                let mut list = Vec::with_capacity(len);
                let mut cost = 0usize;
                for _ in 0..len {
                    let idx = take_u32(cursor, SPILL_CTX)?;
                    let _ = check_dict_idx(dict, idx)?;
                    cost = cost.saturating_add(dict_costs[idx as usize]);
                    list.push(idx);
                }
                mem = mem.saturating_add(len.saturating_mul(size_of::<u32>()));
                uses += 2 + len as u64;
                (Some(list), cost)
            }
            _ => return Err(Error::Conflict(SPILL_CTX)),
        };
        let out_cost = output_base
            .saturating_add(dict_costs[assertion_idx as usize])
            .saturating_add(out_inputs_cost);
        budget::charge(expanded, out_cost)?;
        outputs.push(DictOutput {
            assertion_idx,
            relation,
            ledger_sequence,
            inputs,
        });
    }
    Ok((outputs, mem, uses))
}
