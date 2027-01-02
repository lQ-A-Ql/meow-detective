use std::collections::HashMap;

use super::super::super::Result;
use super::super::binary::{
    relation_from_byte, take_bytes, take_str, take_u16, take_u32, take_u64,
};
use super::demand_outputs::{CompactOutput, CompactRef};

const SPILL_CTX: &str = "archive output spill";

pub(super) fn decode_output_stream(data: &[u8]) -> Result<HashMap<u32, Vec<CompactOutput>>> {
    let mut map: HashMap<u32, Vec<CompactOutput>> = HashMap::new();
    let mut cursor = data;
    while !cursor.is_empty() {
        let entry_len = take_u32(&mut cursor, SPILL_CTX)? as usize;
        let mut body = take_bytes(&mut cursor, entry_len, SPILL_CTX)?;
        let subject_idx = take_u32(&mut body, SPILL_CTX)?;
        let ledger_sequence = take_u64(&mut body, SPILL_CTX)?;
        let relation = relation_from_byte(take_bytes(&mut body, 1, SPILL_CTX)?[0], SPILL_CTX)?;
        let (assertion_case, assertion_key, assertion_ver, assertion_other) =
            match take_bytes(&mut body, 1, SPILL_CTX)?[0] {
                0 => (
                    take_str(&mut body, SPILL_CTX)?,
                    take_str(&mut body, SPILL_CTX)?,
                    take_str(&mut body, SPILL_CTX)?,
                    None,
                ),
                1 => {
                    let len = take_u32(&mut body, SPILL_CTX)? as usize;
                    let json = take_bytes(&mut body, len, SPILL_CTX)?;
                    (
                        String::new(),
                        String::new(),
                        String::new(),
                        Some(serde_json::from_slice(json)?),
                    )
                }
                _ => return Err(super::super::super::Error::Conflict(SPILL_CTX)),
            };
        let inputs_len = take_u16(&mut body, SPILL_CTX)? as usize;
        let mut fixed_inputs = Vec::with_capacity(inputs_len);
        for _ in 0..inputs_len {
            let item = match take_bytes(&mut body, 1, SPILL_CTX)?[0] {
                0 => CompactRef::File(
                    take_u16(&mut body, SPILL_CTX)?,
                    take_str(&mut body, SPILL_CTX)?,
                ),
                1 => CompactRef::Artifact(
                    take_u16(&mut body, SPILL_CTX)?,
                    take_str(&mut body, SPILL_CTX)?,
                ),
                2 => CompactRef::Timeline(
                    take_u16(&mut body, SPILL_CTX)?,
                    take_str(&mut body, SPILL_CTX)?,
                ),
                3 => CompactRef::SourceRevision(
                    take_str(&mut body, SPILL_CTX)?,
                    take_str(&mut body, SPILL_CTX)?,
                    take_u64(&mut body, SPILL_CTX)?,
                ),
                4 => CompactRef::ObjectVersion(
                    take_str(&mut body, SPILL_CTX)?,
                    take_str(&mut body, SPILL_CTX)?,
                ),
                5 => {
                    let len = take_u32(&mut body, SPILL_CTX)? as usize;
                    CompactRef::Other(take_bytes(&mut body, len, SPILL_CTX)?.to_vec())
                }
                _ => return Err(super::super::super::Error::Conflict(SPILL_CTX)),
            };
            fixed_inputs.push(item);
        }
        if !body.is_empty() {
            return Err(super::super::super::Error::Conflict(SPILL_CTX));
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
