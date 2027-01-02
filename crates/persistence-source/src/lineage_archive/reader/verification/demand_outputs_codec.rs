use std::collections::HashMap;

use domain::evidence_lineage::LineageRelationKind;

use super::super::super::{Error, Result};
use super::demand_outputs::{CompactOutput, CompactRef};

pub(super) fn relation_to_byte(relation: LineageRelationKind) -> u8 {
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

pub(super) fn relation_from_byte(byte: u8) -> Result<LineageRelationKind> {
    Ok(match byte {
        0 => LineageRelationKind::ContentDependency,
        1 => LineageRelationKind::RequiredInput,
        2 => LineageRelationKind::SelectedReplica,
        3 => LineageRelationKind::NativeRecovery,
        4 => LineageRelationKind::Observation,
        5 => LineageRelationKind::DeploymentControl,
        6 => LineageRelationKind::Corroboration,
        7 => LineageRelationKind::Conflict,
        _ => return Err(Error::Conflict("archive output spill")),
    })
}

pub(super) fn write_str(out: &mut Vec<u8>, value: &str) -> Result<()> {
    write_bytes(out, value.as_bytes())
}

pub(super) fn write_bytes(out: &mut Vec<u8>, value: &[u8]) -> Result<()> {
    let len = u32::try_from(value.len()).map_err(|_| Error::Limit("archive output field"))?;
    out.extend_from_slice(&len.to_le_bytes());
    out.extend_from_slice(value);
    Ok(())
}

fn take_bytes<'a>(slice: &mut &'a [u8], len: usize) -> Result<&'a [u8]> {
    if slice.len() < len {
        return Err(Error::Conflict("archive output spill"));
    }
    let (head, tail) = slice.split_at(len);
    *slice = tail;
    Ok(head)
}

fn take_u32(slice: &mut &[u8]) -> Result<u32> {
    let bytes: [u8; 4] = take_bytes(slice, 4)?
        .try_into()
        .map_err(|_| Error::Conflict("archive output spill"))?;
    Ok(u32::from_le_bytes(bytes))
}

fn take_u16(slice: &mut &[u8]) -> Result<u16> {
    let bytes: [u8; 2] = take_bytes(slice, 2)?
        .try_into()
        .map_err(|_| Error::Conflict("archive output spill"))?;
    Ok(u16::from_le_bytes(bytes))
}

fn take_u64(slice: &mut &[u8]) -> Result<u64> {
    let bytes: [u8; 8] = take_bytes(slice, 8)?
        .try_into()
        .map_err(|_| Error::Conflict("archive output spill"))?;
    Ok(u64::from_le_bytes(bytes))
}

fn take_str(slice: &mut &[u8]) -> Result<String> {
    let len = take_u32(slice)? as usize;
    let raw = take_bytes(slice, len)?;
    std::str::from_utf8(raw)
        .map(str::to_owned)
        .map_err(|_| Error::Conflict("archive output spill"))
}

pub(super) fn decode_output_stream(data: &[u8]) -> Result<HashMap<u32, Vec<CompactOutput>>> {
    let mut map: HashMap<u32, Vec<CompactOutput>> = HashMap::new();
    let mut cursor = data;
    while !cursor.is_empty() {
        let entry_len = take_u32(&mut cursor)? as usize;
        let mut body = take_bytes(&mut cursor, entry_len)?;
        let subject_idx = take_u32(&mut body)?;
        let ledger_sequence = take_u64(&mut body)?;
        let relation = relation_from_byte(take_bytes(&mut body, 1)?[0])?;
        let (assertion_case, assertion_key, assertion_ver, assertion_other) =
            match take_bytes(&mut body, 1)?[0] {
                0 => (
                    take_str(&mut body)?,
                    take_str(&mut body)?,
                    take_str(&mut body)?,
                    None,
                ),
                1 => {
                    let len = take_u32(&mut body)? as usize;
                    let json = take_bytes(&mut body, len)?;
                    (
                        String::new(),
                        String::new(),
                        String::new(),
                        Some(serde_json::from_slice(json)?),
                    )
                }
                _ => return Err(Error::Conflict("archive output spill")),
            };
        let inputs_len = take_u16(&mut body)? as usize;
        let mut fixed_inputs = Vec::with_capacity(inputs_len);
        for _ in 0..inputs_len {
            let item = match take_bytes(&mut body, 1)?[0] {
                0 => CompactRef::File(take_u16(&mut body)?, take_str(&mut body)?),
                1 => CompactRef::Artifact(take_u16(&mut body)?, take_str(&mut body)?),
                2 => CompactRef::Timeline(take_u16(&mut body)?, take_str(&mut body)?),
                3 => CompactRef::SourceRevision(
                    take_str(&mut body)?,
                    take_str(&mut body)?,
                    take_u64(&mut body)?,
                ),
                4 => CompactRef::ObjectVersion(take_str(&mut body)?, take_str(&mut body)?),
                5 => {
                    let len = take_u32(&mut body)? as usize;
                    CompactRef::Other(take_bytes(&mut body, len)?.to_vec())
                }
                _ => return Err(Error::Conflict("archive output spill")),
            };
            fixed_inputs.push(item);
        }
        if !body.is_empty() {
            return Err(Error::Conflict("archive output spill"));
        }
        map.entry(subject_idx).or_default().push(CompactOutput {
            assertion_case,
            assertion_key,
            assertion_ver,
            assertion_other,
            fixed_inputs,
            relation,
            ledger_sequence,
        });
    }
    Ok(map)
}
