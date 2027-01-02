use std::{
    collections::HashMap,
    fs::File,
    io::{BufReader, BufWriter, Read, Seek, Write},
    path::Path,
};

use blake3::Hasher;
use domain::evidence_lineage::{EvidenceKind, EvidenceRef, GenerationRef, LineageRelationKind};
use persistence_sqlite::DbError;

use super::super::super::{Error, Result};
use super::super::binary::{relation_to_byte, write_bytes, write_str};
use super::demand_outputs_codec::decode_output_stream;

const FIELD_LIMIT_CTX: &str = "archive output field";

const OUTPUT_MEM_LIMIT: usize = 24 * 1024 * 1024;
pub(super) const OUTPUT_BUCKETS: usize = 8;
const MAX_OUTPUTS_PER_SUBJECT: u32 = 4096;
const SPILL_BUFFER_BYTES: usize = 64 * 1024;

pub(in crate::lineage_archive::reader) struct CompactOutput {
    pub(in crate::lineage_archive::reader) assertion_case: String,
    pub(in crate::lineage_archive::reader) assertion_key: String,
    pub(in crate::lineage_archive::reader) assertion_ver: String,
    pub(in crate::lineage_archive::reader) assertion_other: Option<EvidenceRef>,
    pub(in crate::lineage_archive::reader) fixed_inputs: Vec<CompactRef>,
    pub(in crate::lineage_archive::reader) relation: LineageRelationKind,
    pub(in crate::lineage_archive::reader) ledger_sequence: u64,
}

pub(in crate::lineage_archive::reader) enum CompactRef {
    File(u16, String),
    Artifact(u16, String),
    Timeline(u16, String),
    SourceRevision(String, String, u64),
    ObjectVersion(String, String),
    Other(Vec<u8>),
}

struct OutputBucket {
    writer: BufWriter<File>,
    digest: Hasher,
    bytes: u64,
    entries: u64,
}

/// Compact binary store for historical outputs keyed by `subject_idx`,
/// interning `GenerationRef`s, omitting redundant `subject`, and spilling into
/// 8 sequential BLAKE3-verified bucket files when exceeding `mem_limit`.
pub(in crate::lineage_archive::reader) struct CompactOutputStore {
    root: std::path::PathBuf,
    mem_limit: usize,
    subject_buckets: Vec<u8>,
    counts: Vec<u32>,
    generations: Vec<GenerationRef>,
    gen_map: HashMap<(String, String, u64, String), u16>,
    in_mem: Vec<u8>,
    buckets: Option<Vec<OutputBucket>>,
    pub(super) spill_bytes: u64,
}

impl CompactOutputStore {
    pub(super) fn new(root: &Path, subject_buckets: Vec<u8>) -> Self {
        Self::with_limit(root, subject_buckets, OUTPUT_MEM_LIMIT)
    }

    pub(in crate::lineage_archive::reader) fn with_limit(
        root: &Path,
        subject_buckets: Vec<u8>,
        mem_limit: usize,
    ) -> Self {
        let len = subject_buckets.len();
        Self {
            root: root.to_owned(),
            mem_limit,
            subject_buckets,
            counts: vec![0; len],
            generations: Vec::new(),
            gen_map: HashMap::new(),
            in_mem: Vec::new(),
            buckets: None,
            spill_bytes: 0,
        }
    }

    pub(in crate::lineage_archive::reader) fn generations(&self) -> &[GenerationRef] {
        &self.generations
    }

    pub(in crate::lineage_archive::reader) fn push(
        &mut self,
        subject_idx: u32,
        assertion: &EvidenceRef,
        fixed_inputs: &[EvidenceRef],
        relation: LineageRelationKind,
        ledger_sequence: u64,
    ) -> Result<()> {
        let s = subject_idx as usize;
        let count = self.counts[s]
            .checked_add(1)
            .ok_or(Error::Limit("availability references"))?;
        if count > MAX_OUTPUTS_PER_SUBJECT {
            return Err(Error::Limit("availability references"));
        }
        self.counts[s] = count;
        let encoded = self.encode_output(
            subject_idx,
            assertion,
            fixed_inputs,
            relation,
            ledger_sequence,
        )?;
        if self.buckets.is_some() {
            self.write_to_buckets(subject_idx, &encoded)?;
            return Ok(());
        }
        self.in_mem.extend_from_slice(&encoded);
        if self.in_mem.len() >= self.mem_limit {
            self.spill_all()?;
        }
        Ok(())
    }

    fn intern_gen(&mut self, generation: &GenerationRef) -> Result<u16> {
        let src = generation.source_revision();
        let key = (
            src.case_id.clone(),
            src.source_id.clone(),
            src.revision,
            generation.generation().to_owned(),
        );
        if let Some(&idx) = self.gen_map.get(&key) {
            return Ok(idx);
        }
        let idx = u16::try_from(self.generations.len())
            .map_err(|_| Error::Limit("archive output generations"))?;
        self.generations.push(generation.clone());
        self.gen_map.insert(key, idx);
        Ok(idx)
    }

    fn encode_output(
        &mut self,
        subject_idx: u32,
        assertion: &EvidenceRef,
        fixed_inputs: &[EvidenceRef],
        relation: LineageRelationKind,
        ledger_sequence: u64,
    ) -> Result<Vec<u8>> {
        let mut body = Vec::with_capacity(128);
        body.extend_from_slice(&subject_idx.to_le_bytes());
        body.extend_from_slice(&ledger_sequence.to_le_bytes());
        body.push(relation_to_byte(relation));
        if let Some(id) = assertion.assertion_identity() {
            body.push(0);
            write_str(&mut body, id.case_id(), FIELD_LIMIT_CTX)?;
            write_str(&mut body, id.logical_key(), FIELD_LIMIT_CTX)?;
            write_str(&mut body, id.version_id(), FIELD_LIMIT_CTX)?;
        } else {
            body.push(1);
            let json = serde_json::to_vec(assertion)?;
            write_bytes(&mut body, &json, FIELD_LIMIT_CTX)?;
        }
        let inputs_len =
            u16::try_from(fixed_inputs.len()).map_err(|_| Error::Limit("archive fixed inputs"))?;
        body.extend_from_slice(&inputs_len.to_le_bytes());
        for input in fixed_inputs {
            self.encode_ref(&mut body, input)?;
        }
        let entry_len =
            u32::try_from(body.len()).map_err(|_| Error::Limit("archive output record"))?;
        let mut out = Vec::with_capacity(4 + body.len());
        out.extend_from_slice(&entry_len.to_le_bytes());
        out.extend_from_slice(&body);
        Ok(out)
    }

    fn encode_ref(&mut self, out: &mut Vec<u8>, input: &EvidenceRef) -> Result<()> {
        match input.kind() {
            EvidenceKind::File | EvidenceKind::Artifact | EvidenceKind::Timeline => {
                if let (Some(gen), Some(local)) = (input.generation(), input.local_id()) {
                    let tag = match input.kind() {
                        EvidenceKind::File => 0u8,
                        EvidenceKind::Artifact => 1u8,
                        _ => 2u8,
                    };
                    let gen_idx = self.intern_gen(gen)?;
                    out.push(tag);
                    out.extend_from_slice(&gen_idx.to_le_bytes());
                    return write_str(out, local, FIELD_LIMIT_CTX);
                }
            }
            EvidenceKind::SourceRevision => {
                if let Some(src) = input.source() {
                    out.push(3);
                    write_str(out, &src.case_id, FIELD_LIMIT_CTX)?;
                    write_str(out, &src.source_id, FIELD_LIMIT_CTX)?;
                    out.extend_from_slice(&src.revision.to_le_bytes());
                    return Ok(());
                }
            }
            EvidenceKind::ObjectVersion => {
                if let Some(id) = input.object_version_id() {
                    out.push(4);
                    write_str(out, input.case_id(), FIELD_LIMIT_CTX)?;
                    return write_str(out, &id.0, FIELD_LIMIT_CTX);
                }
            }
            _ => {}
        }
        out.push(5);
        write_bytes(out, &serde_json::to_vec(input)?, FIELD_LIMIT_CTX)
    }

    fn spill_all(&mut self) -> Result<()> {
        let mut buckets = Vec::with_capacity(OUTPUT_BUCKETS);
        for _ in 0..OUTPUT_BUCKETS {
            let file = tempfile::tempfile_in(&self.root).map_err(DbError::Io)?;
            buckets.push(OutputBucket {
                writer: BufWriter::with_capacity(SPILL_BUFFER_BYTES, file),
                digest: Hasher::new(),
                bytes: 0,
                entries: 0,
            });
        }
        let data = std::mem::take(&mut self.in_mem);
        self.buckets = Some(buckets);
        let mut pos = 0usize;
        while pos < data.len() {
            if pos + 8 > data.len() {
                return Err(Error::Conflict("archive output spill"));
            }
            let len_bytes: [u8; 4] = data[pos..pos + 4]
                .try_into()
                .map_err(|_| Error::Conflict("archive output spill"))?;
            let entry_len = u32::from_le_bytes(len_bytes) as usize;
            let end = pos
                .checked_add(4 + entry_len)
                .filter(|&end| end <= data.len())
                .ok_or(Error::Conflict("archive output spill"))?;
            let subj_bytes: [u8; 4] = data[pos + 4..pos + 8]
                .try_into()
                .map_err(|_| Error::Conflict("archive output spill"))?;
            let subject_idx = u32::from_le_bytes(subj_bytes);
            self.write_to_buckets(subject_idx, &data[pos..end])?;
            pos = end;
        }
        Ok(())
    }

    fn write_to_buckets(&mut self, subject_idx: u32, encoded: &[u8]) -> Result<()> {
        let mask = self.subject_buckets[subject_idx as usize];
        let buckets = self.buckets.as_mut().expect("output buckets");
        for (b, bucket) in buckets.iter_mut().enumerate() {
            if mask & (1u8 << b) != 0 {
                bucket.writer.write_all(encoded).map_err(DbError::Io)?;
                bucket.digest.update(encoded);
                bucket.bytes += encoded.len() as u64;
                bucket.entries += 1;
                self.spill_bytes += encoded.len() as u64;
            }
        }
        Ok(())
    }

    pub(in crate::lineage_archive::reader) fn is_spilled(&self) -> bool {
        self.buckets.is_some()
    }

    pub(super) fn load_all(&mut self) -> Result<HashMap<u32, Vec<CompactOutput>>> {
        let data = std::mem::take(&mut self.in_mem);
        decode_output_stream(&data)
    }

    pub(in crate::lineage_archive::reader) fn load_bucket(
        &mut self,
        bucket_idx: usize,
    ) -> Result<HashMap<u32, Vec<CompactOutput>>> {
        let bucket = &mut self.buckets.as_mut().expect("output buckets")[bucket_idx];
        bucket.writer.flush().map_err(DbError::Io)?;
        let file = bucket.writer.get_mut();
        file.rewind().map_err(DbError::Io)?;
        let mut reader = BufReader::with_capacity(SPILL_BUFFER_BYTES, file);
        let mut data = Vec::with_capacity(bucket.bytes as usize);
        reader.read_to_end(&mut data).map_err(DbError::Io)?;
        if data.len() as u64 != bucket.bytes
            || *blake3::hash(&data).as_bytes() != *bucket.digest.clone().finalize().as_bytes()
        {
            return Err(Error::Conflict("archive output spill"));
        }
        let decoded = decode_output_stream(&data)?;
        let total: usize = decoded.values().map(Vec::len).sum();
        if total as u64 != bucket.entries {
            return Err(Error::Conflict("archive output spill"));
        }
        Ok(decoded)
    }
}
