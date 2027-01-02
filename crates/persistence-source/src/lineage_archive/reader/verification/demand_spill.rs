use std::{
    fs::File,
    io::{BufReader, Read},
};

use blake3::Hasher;
use domain::evidence_lineage::{EvidenceRef, GenerationRef};
use persistence_sqlite::DbError;

use super::super::super::{Error, Result};
use super::demand::{InputSlot, TargetRow, UniqueParent, UniqueSubject};

pub(super) struct CompactTargetRow {
    pub(super) exec_key: String,
    pub(super) exec_ver: String,
    pub(super) subject_idx: u32,
    pub(super) slots: Vec<InputSlot>,
}

pub(super) struct TargetSpill {
    pub(super) file: File,
    pub(super) digest: Hasher,
    pub(super) bytes: u64,
    pub(super) rows: u64,
}

pub(super) enum TargetRowReader {
    InMemory {
        pos: usize,
        arena: String,
        rows: Vec<TargetRow>,
        inputs: Vec<InputSlot>,
        generation: GenerationRef,
        subjects: Vec<UniqueSubject>,
        parents: Vec<UniqueParent>,
        other_inputs: Vec<EvidenceRef>,
    },
    Spilled {
        reader: BufReader<File>,
        hasher: Box<Hasher>,
        expected_digest: [u8; 32],
        expected_bytes: u64,
        observed_bytes: u64,
        remaining: u64,
        generation: GenerationRef,
        subjects: Vec<UniqueSubject>,
        parents: Vec<UniqueParent>,
        other_inputs: Vec<EvidenceRef>,
    },
}

impl TargetRowReader {
    pub(super) fn generation(&self) -> &GenerationRef {
        match self {
            Self::InMemory { generation, .. } | Self::Spilled { generation, .. } => generation,
        }
    }

    pub(super) fn subjects(&self) -> &[UniqueSubject] {
        match self {
            Self::InMemory { subjects, .. } | Self::Spilled { subjects, .. } => subjects,
        }
    }

    pub(super) fn parents(&self) -> &[UniqueParent] {
        match self {
            Self::InMemory { parents, .. } | Self::Spilled { parents, .. } => parents,
        }
    }

    pub(super) fn other_inputs(&self) -> &[EvidenceRef] {
        match self {
            Self::InMemory { other_inputs, .. } | Self::Spilled { other_inputs, .. } => {
                other_inputs
            }
        }
    }

    pub(super) fn next_row(&mut self) -> Result<Option<CompactTargetRow>> {
        match self {
            Self::InMemory {
                pos,
                arena,
                rows,
                inputs,
                ..
            } => {
                let Some(row) = rows.get(*pos) else {
                    return Ok(None);
                };
                *pos += 1;
                let key =
                    &arena[row.exec_key.0 as usize..(row.exec_key.0 + row.exec_key.1) as usize];
                let ver =
                    &arena[row.exec_ver.0 as usize..(row.exec_ver.0 + row.exec_ver.1) as usize];
                let start = row.inputs_start as usize;
                Ok(Some(CompactTargetRow {
                    exec_key: key.to_owned(),
                    exec_ver: ver.to_owned(),
                    subject_idx: row.subject_idx,
                    slots: inputs[start..start + row.inputs_len as usize].to_vec(),
                }))
            }
            Self::Spilled {
                reader,
                hasher,
                expected_digest,
                expected_bytes,
                observed_bytes,
                remaining,
                ..
            } => {
                if *remaining == 0 {
                    let mut tail = [0u8; 1];
                    if *observed_bytes != *expected_bytes
                        || *hasher.clone().finalize().as_bytes() != *expected_digest
                        || reader.read(&mut tail).map_err(DbError::Io)? != 0
                    {
                        return Err(Error::Conflict("archive target spill"));
                    }
                    return Ok(None);
                }
                *remaining -= 1;
                read_spilled_target(reader, hasher, observed_bytes).map(Some)
            }
        }
    }
}

pub(super) fn encode_target_row(arena: &str, inputs: &[InputSlot], row: &TargetRow) -> Vec<u8> {
    let key = &arena[row.exec_key.0 as usize..(row.exec_key.0 + row.exec_key.1) as usize];
    let ver = &arena[row.exec_ver.0 as usize..(row.exec_ver.0 + row.exec_ver.1) as usize];
    let mut buf = Vec::with_capacity(18 + key.len() + ver.len() + row.inputs_len as usize * 5);
    buf.extend_from_slice(&(key.len() as u32).to_le_bytes());
    buf.extend_from_slice(key.as_bytes());
    buf.extend_from_slice(&(ver.len() as u32).to_le_bytes());
    buf.extend_from_slice(ver.as_bytes());
    buf.extend_from_slice(&row.subject_idx.to_le_bytes());
    buf.extend_from_slice(&row.inputs_len.to_le_bytes());
    let start = row.inputs_start as usize;
    for slot in &inputs[start..start + row.inputs_len as usize] {
        match *slot {
            InputSlot::Parent(idx) => {
                buf.push(0);
                buf.extend_from_slice(&idx.to_le_bytes());
            }
            InputSlot::Other(idx) => {
                buf.push(1);
                buf.extend_from_slice(&idx.to_le_bytes());
            }
        }
    }
    buf
}

fn read_spilled_target(
    reader: &mut impl Read,
    hasher: &mut Hasher,
    observed: &mut u64,
) -> Result<CompactTargetRow> {
    let exec_key = read_lp_string(reader, hasher, observed)?;
    let exec_ver = read_lp_string(reader, hasher, observed)?;
    let subject_idx = read_u32_hashed(reader, hasher, observed)?;
    let mut len_buf = [0u8; 2];
    read_exact_hashed(reader, hasher, observed, &mut len_buf)?;
    let inputs_len = u16::from_le_bytes(len_buf) as usize;
    let mut slots = Vec::with_capacity(inputs_len);
    for _ in 0..inputs_len {
        let mut tag = [0u8; 1];
        read_exact_hashed(reader, hasher, observed, &mut tag)?;
        let idx = read_u32_hashed(reader, hasher, observed)?;
        match tag[0] {
            0 => slots.push(InputSlot::Parent(idx)),
            1 => slots.push(InputSlot::Other(idx)),
            _ => return Err(Error::Conflict("archive target spill")),
        }
    }
    Ok(CompactTargetRow {
        exec_key,
        exec_ver,
        subject_idx,
        slots,
    })
}

fn read_exact_hashed(
    reader: &mut impl Read,
    hasher: &mut Hasher,
    observed: &mut u64,
    buf: &mut [u8],
) -> Result<()> {
    reader.read_exact(buf).map_err(DbError::Io)?;
    hasher.update(buf);
    *observed += buf.len() as u64;
    Ok(())
}

fn read_u32_hashed(reader: &mut impl Read, hasher: &mut Hasher, observed: &mut u64) -> Result<u32> {
    let mut buf = [0u8; 4];
    read_exact_hashed(reader, hasher, observed, &mut buf)?;
    Ok(u32::from_le_bytes(buf))
}

fn read_lp_string(
    reader: &mut impl Read,
    hasher: &mut Hasher,
    observed: &mut u64,
) -> Result<String> {
    let len = read_u32_hashed(reader, hasher, observed)? as usize;
    let mut buf = vec![0u8; len];
    read_exact_hashed(reader, hasher, observed, &mut buf)?;
    String::from_utf8(buf).map_err(|_| Error::Conflict("archive target spill"))
}
