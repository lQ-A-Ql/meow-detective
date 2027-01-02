use std::collections::HashSet;

use domain::evidence_lineage::{
    AssertionIdentity, EvidenceKind, EvidenceRef, GenerationRef, LineageRelationKind,
};
use domain::{ArtifactId, FileEntryId, TimelineEventId};

use super::batch::{DictEntry, DictOutput, DictRow, RegistrationBatchFrame};
use super::replay::InMemoryBatchFrame;
use super::{budget, Error, Result, REGISTRATION_BATCH_ROWS};

const FRAME_VERSION: u8 = 1;
const MAX_OUTPUTS_PER_SUBJECT: usize = 4096;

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
        encode_ref(out, entry, generation)?;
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
            write_str(out, id)
        }
        DictEntry::Artifact(id) => {
            out.push(1);
            write_str(out, id)
        }
        DictEntry::Timeline(id) => {
            out.push(2);
            write_str(out, id)
        }
        DictEntry::Source => {
            out.push(3);
            Ok(())
        }
        DictEntry::Assertion(key, ver) => {
            out.push(4);
            write_str(out, key)?;
            write_str(out, ver)
        }
        DictEntry::Other(reference) => {
            out.push(5);
            write_bytes(out, &serde_json::to_vec(reference)?)
        }
    }
}

fn encode_ref(
    out: &mut Vec<u8>,
    reference: &EvidenceRef,
    generation: &GenerationRef,
) -> Result<()> {
    if reference.generation() == Some(generation) {
        if let Some(id) = reference.local_id() {
            let tag = match reference.kind() {
                EvidenceKind::File => Some(0u8),
                EvidenceKind::Artifact => Some(1u8),
                EvidenceKind::Timeline => Some(2u8),
                _ => None,
            };
            if let Some(tag) = tag {
                out.push(tag);
                return write_str(out, id);
            }
        }
    }
    if reference.kind() == EvidenceKind::SourceRevision
        && reference.source() == Some(generation.source_revision())
    {
        out.push(3);
        return Ok(());
    }
    if let Some(identity) = reference.assertion_identity() {
        if identity.case_id() == generation.case_id() {
            out.push(4);
            write_str(out, identity.logical_key())?;
            return write_str(out, identity.version_id());
        }
    }
    out.push(5);
    write_bytes(out, &serde_json::to_vec(reference)?)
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
    if take_u8(&mut cursor)? != FRAME_VERSION {
        return Err(Error::Conflict("archive registration spill"));
    }
    let dict_len = take_u32(&mut cursor)? as usize;
    let row_count = take_u32(&mut cursor)? as usize;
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
        return Err(Error::Conflict("archive registration spill"));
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
    Ok(match take_u8(cursor)? {
        0 => EvidenceRef::file(generation.clone(), FileEntryId(take_str(cursor)?))?,
        1 => EvidenceRef::artifact(generation.clone(), ArtifactId(take_str(cursor)?))?,
        2 => EvidenceRef::timeline(generation.clone(), TimelineEventId(take_str(cursor)?))?,
        3 => EvidenceRef::source_revision(generation.source_revision().clone())?,
        4 => {
            let key = take_str(cursor)?;
            let ver = take_str(cursor)?;
            EvidenceRef::assertion(AssertionIdentity::new(generation.case_id(), key, ver)?)?
        }
        5 => {
            let len = take_u32(cursor)? as usize;
            let raw = take_bytes(cursor, len)?;
            serde_json::from_slice(raw)?
        }
        _ => return Err(Error::Conflict("archive registration spill")),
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
    let exec_idx = take_u32(cursor)?;
    let _ = check_dict_idx(dict, exec_idx)?;
    let subject_idx = take_u32(cursor)?;
    let subject = check_dict_idx(dict, subject_idx)?;
    if !matches!(
        subject.kind(),
        EvidenceKind::Artifact | EvidenceKind::Timeline
    ) {
        return Err(Error::Binding("processing archive evidence"));
    }
    let inputs_len = take_u16(cursor)? as usize;
    let mut inputs = Vec::with_capacity(inputs_len);
    let mut inputs_cost = 0usize;
    for _ in 0..inputs_len {
        let idx = take_u32(cursor)?;
        let _ = check_dict_idx(dict, idx)?;
        inputs_cost = inputs_cost.saturating_add(dict_costs[idx as usize]);
        inputs.push(idx);
    }
    let mut historical_parents = Vec::with_capacity(inputs_len);
    for _ in 0..inputs_len {
        match take_u8(cursor)? {
            0 => historical_parents.push(false),
            1 => historical_parents.push(true),
            _ => return Err(Error::Conflict("archive registration spill")),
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
    let outputs = match take_u8(cursor)? {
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
        _ => return Err(Error::Conflict("archive registration spill")),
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
    let out_len = take_u16(cursor)? as usize;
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
        let assertion_idx = take_u32(cursor)?;
        let _ = check_dict_idx(dict, assertion_idx)?;
        let relation = relation_from_byte(take_u8(cursor)?)?;
        let ledger_sequence = take_u64(cursor)?;
        let (inputs, out_inputs_cost) = match take_u8(cursor)? {
            1 => {
                uses += 2 + row_inputs_len as u64;
                (None, row_inputs_cost)
            }
            0 => {
                let len = take_u16(cursor)? as usize;
                let mut list = Vec::with_capacity(len);
                let mut cost = 0usize;
                for _ in 0..len {
                    let idx = take_u32(cursor)?;
                    let _ = check_dict_idx(dict, idx)?;
                    cost = cost.saturating_add(dict_costs[idx as usize]);
                    list.push(idx);
                }
                mem = mem.saturating_add(len.saturating_mul(size_of::<u32>()));
                uses += 2 + len as u64;
                (Some(list), cost)
            }
            _ => return Err(Error::Conflict("archive registration spill")),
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

fn relation_to_byte(relation: LineageRelationKind) -> u8 {
    match relation {
        LineageRelationKind::ContentDependency => 0,
        LineageRelationKind::RequiredInput => 1,
        LineageRelationKind::SelectedReplica => 2,
        LineageRelationKind::NativeRecovery => 3,
        LineageRelationKind::Observation => 4,
        LineageRelationKind::DeploymentControl => 5,
        LineageRelationKind::Corroboration => 6,
        LineageRelationKind::Conflict => 7,
    }
}

fn relation_from_byte(byte: u8) -> Result<LineageRelationKind> {
    Ok(match byte {
        0 => LineageRelationKind::ContentDependency,
        1 => LineageRelationKind::RequiredInput,
        2 => LineageRelationKind::SelectedReplica,
        3 => LineageRelationKind::NativeRecovery,
        4 => LineageRelationKind::Observation,
        5 => LineageRelationKind::DeploymentControl,
        6 => LineageRelationKind::Corroboration,
        7 => LineageRelationKind::Conflict,
        _ => return Err(Error::Conflict("archive registration spill")),
    })
}

fn write_str(out: &mut Vec<u8>, value: &str) -> Result<()> {
    write_bytes(out, value.as_bytes())
}

fn write_bytes(out: &mut Vec<u8>, value: &[u8]) -> Result<()> {
    let len = u32::try_from(value.len()).map_err(|_| Error::Limit("archive registration row"))?;
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(value);
    Ok(())
}

fn take_bytes<'a>(cursor: &mut &'a [u8], len: usize) -> Result<&'a [u8]> {
    if cursor.len() < len {
        return Err(Error::Conflict("archive registration spill"));
    }
    let (head, tail) = cursor.split_at(len);
    *cursor = tail;
    Ok(head)
}

fn take_u8(cursor: &mut &[u8]) -> Result<u8> {
    Ok(take_bytes(cursor, 1)?[0])
}

fn take_u16(cursor: &mut &[u8]) -> Result<u16> {
    let raw: [u8; 2] = take_bytes(cursor, 2)?
        .try_into()
        .map_err(|_| Error::Conflict("archive registration spill"))?;
    Ok(u16::from_le_bytes(raw))
}

fn take_u32(cursor: &mut &[u8]) -> Result<u32> {
    let raw: [u8; 4] = take_bytes(cursor, 4)?
        .try_into()
        .map_err(|_| Error::Conflict("archive registration spill"))?;
    Ok(u32::from_le_bytes(raw))
}

fn take_u64(cursor: &mut &[u8]) -> Result<u64> {
    let raw: [u8; 8] = take_bytes(cursor, 8)?
        .try_into()
        .map_err(|_| Error::Conflict("archive registration spill"))?;
    Ok(u64::from_le_bytes(raw))
}

fn take_str(cursor: &mut &[u8]) -> Result<String> {
    let len = take_u32(cursor)? as usize;
    let raw = take_bytes(cursor, len)?;
    std::str::from_utf8(raw)
        .map(str::to_owned)
        .map_err(|_| Error::Conflict("archive registration spill"))
}
