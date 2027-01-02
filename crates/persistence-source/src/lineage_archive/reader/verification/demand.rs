use std::{
    collections::HashMap,
    fs::File,
    io::{BufReader, BufWriter, Seek, Write},
    path::Path,
};

use blake3::Hasher;
use domain::{
    evidence_lineage::{
        AssertionIdentity, EvidenceKind, EvidenceRef, ExecutionEvidenceLink, GenerationRef,
    },
    structure::SourceRevisionRef,
    FileEntryId,
};
use persistence_sqlite::repositories::ArchiveSeal;
use persistence_sqlite::DbError;

use super::super::super::history::cmp_encoded_id;
use super::super::super::{Error, NativeRecord, Result};
use super::super::registration::RegistrationInput;
use super::demand_outputs::OUTPUT_BUCKETS;
use super::demand_spill::{encode_target_row, TargetRowReader, TargetSpill};
use super::processing_merge::RefKey;

const TARGET_MEM_LIMIT: usize = 16 * 1024 * 1024;
pub(in crate::lineage_archive) const SEALED_TARGETS_MAX_BYTES: usize = 32 * 1024 * 1024;
const SPILL_BUFFER_BYTES: usize = 64 * 1024;

#[derive(Clone, Copy)]
pub(in crate::lineage_archive::reader) enum InputSlot {
    Parent(u32),
    Other(u32),
}

#[derive(Clone, Copy)]
pub(super) struct TargetRow {
    pub(super) exec_key: (u32, u32),
    pub(super) exec_ver: (u32, u32),
    pub(super) subject_idx: u32,
    pub(super) inputs_start: u32,
    pub(super) inputs_len: u16,
}

pub(in crate::lineage_archive::reader) struct UniqueSubject {
    pub(super) canonical_id: String,
    pub(in crate::lineage_archive::reader) kind: u8,
    pub(in crate::lineage_archive::reader) local_id: String,
}

impl UniqueSubject {
    pub(super) fn evidence_kind(&self) -> EvidenceKind {
        match self.kind {
            0 => EvidenceKind::Artifact,
            _ => EvidenceKind::Timeline,
        }
    }
}

pub(in crate::lineage_archive::reader) struct UniqueParent {
    pub(in crate::lineage_archive::reader) canonical_id: String,
    pub(in crate::lineage_archive::reader) file_entry_id: FileEntryId,
}

/// Bounded typed target demand collected during fresh sealing (`writer.rs`)
/// or during Phase 1 `RecordScan` (`verification/processing.rs`).
pub(in crate::lineage_archive) struct TargetDemand {
    root: Option<std::path::PathBuf>,
    mem_limit: usize,
    expected_count: u64,
    subject_buckets: Vec<u8>,
    pub(super) scope: SourceRevisionRef,
    pub(super) generation: GenerationRef,
    receipt_id: String,
    pub(super) execution: Option<ExecutionEvidenceLink>,
    pub(super) parents: Vec<UniqueParent>,
    parent_map: HashMap<String, u32>,
    pub(super) subjects: Vec<UniqueSubject>,
    subject_map: HashMap<String, u32>,
    other_inputs: Vec<EvidenceRef>,
    other_map: HashMap<String, Vec<u32>>,
    arena: String,
    rows: Vec<TargetRow>,
    inputs: Vec<InputSlot>,
    spill: Option<TargetSpill>,
    pub(in crate::lineage_archive) count: u64,
    row_mem_bytes: usize,
    overflowed_without_root: bool,
}

impl TargetDemand {
    pub(in crate::lineage_archive) fn for_writer(
        receipt: &domain::evidence_lineage::ReceiptRef,
    ) -> Self {
        let generation = receipt.generation().clone();
        Self::new(
            None,
            SEALED_TARGETS_MAX_BYTES,
            0,
            generation.source_revision().clone(),
            generation,
            receipt.id().to_owned(),
        )
    }

    pub(super) fn for_verification(
        root: &Path,
        seal: &ArchiveSeal,
        generation: &GenerationRef,
    ) -> Self {
        let scope = SourceRevisionRef {
            case_id: generation.case_id().to_owned(),
            source_id: seal.source_id.clone(),
            revision: seal.revision,
        };
        Self::new(
            Some(root.to_owned()),
            TARGET_MEM_LIMIT,
            seal.count,
            scope,
            generation.clone(),
            seal.receipt_id.clone(),
        )
    }

    fn new(
        root: Option<std::path::PathBuf>,
        mem_limit: usize,
        expected_count: u64,
        scope: SourceRevisionRef,
        generation: GenerationRef,
        receipt_id: String,
    ) -> Self {
        Self {
            root,
            mem_limit,
            expected_count,
            subject_buckets: Vec::new(),
            scope,
            generation,
            receipt_id,
            execution: None,
            parents: Vec::new(),
            parent_map: HashMap::new(),
            subjects: Vec::new(),
            subject_map: HashMap::new(),
            other_inputs: Vec::new(),
            other_map: HashMap::new(),
            arena: String::new(),
            rows: Vec::new(),
            inputs: Vec::new(),
            spill: None,
            count: 0,
            row_mem_bytes: 0,
            overflowed_without_root: false,
        }
    }

    pub(in crate::lineage_archive) fn push_native(&mut self, record: &NativeRecord) -> bool {
        if self.overflowed_without_root {
            return false;
        }
        if self.push_input(record).is_err() {
            self.overflowed_without_root = true;
            return false;
        }
        true
    }

    pub(in crate::lineage_archive) fn overflowed(&self) -> bool {
        self.overflowed_without_root
    }

    pub(super) fn attach_root(&mut self, root: &Path) {
        self.root = Some(root.to_owned());
        self.mem_limit = TARGET_MEM_LIMIT;
    }

    pub(super) fn ref_key_str(&self, key: RefKey) -> &str {
        match key {
            RefKey::Parent(idx) | RefKey::Both(idx, _) => &self.parents[idx as usize].canonical_id,
            RefKey::Subject(idx) => &self.subjects[idx as usize].canonical_id,
        }
    }

    pub(super) fn release_intern_maps(&mut self) {
        self.parent_map.clear();
        self.parent_map.shrink_to_fit();
        self.subject_map.clear();
        self.subject_map.shrink_to_fit();
        self.other_map.clear();
        self.other_map.shrink_to_fit();
    }

    pub(super) fn push_input<R: RegistrationInput>(&mut self, record: &R) -> Result<()> {
        self.check_execution(record.execution())?;
        let subject = record.subject();
        let kind = match subject.kind() {
            EvidenceKind::Artifact => 0u8,
            EvidenceKind::Timeline => 1u8,
            _ => return Err(Error::Binding("processing archive evidence")),
        };
        if subject.source() != Some(&self.scope) || subject.generation() != Some(&self.generation) {
            return Err(Error::Binding("archive subject scope"));
        }
        let subject_idx = self.intern_subject(subject, kind)?;
        let inputs_start = self.inputs.len();
        let fixed_inputs = record.fixed_inputs();
        if fixed_inputs.len() > u16::MAX as usize {
            return Err(Error::Limit("archive fixed inputs"));
        }
        for parent in fixed_inputs {
            let slot = if parent.kind() == EvidenceKind::File
                && parent.generation() == Some(&self.generation)
            {
                if parent.source() != Some(&self.scope) {
                    return Err(Error::Binding("archive parent scope"));
                }
                InputSlot::Parent(self.intern_parent(parent)?)
            } else {
                InputSlot::Other(self.intern_other(parent)?)
            };
            self.inputs.push(slot);
        }
        let identity = record
            .execution()
            .subject()
            .assertion_identity()
            .ok_or(Error::Binding("archive execution subject"))?;
        if identity.case_id() != self.generation.case_id() {
            return Err(Error::Binding("archive execution case"));
        }
        self.append_row(identity, subject_idx, inputs_start, fixed_inputs.len())
    }

    fn check_execution(&mut self, link: &ExecutionEvidenceLink) -> Result<()> {
        if let Some(expected) = &self.execution {
            if link.subject().case_id() != expected.subject().case_id()
                || link.run_id() != expected.run_id()
                || link.work_key() != expected.work_key()
                || link.attempt() != expected.attempt()
                || link.verification().receipt() != expected.verification().receipt()
            {
                return Err(Error::Conflict("archive execution binding"));
            }
        } else {
            if link.verification().receipt().id() != self.receipt_id
                || link.verification().receipt().generation() != &self.generation
            {
                return Err(Error::Conflict("archive execution receipt"));
            }
            self.execution = Some(link.clone());
        }
        Ok(())
    }

    fn append_row(
        &mut self,
        identity: &AssertionIdentity,
        subject_idx: u32,
        inputs_start: usize,
        inputs_len: usize,
    ) -> Result<()> {
        if let Some(q) = self
            .count
            .saturating_mul(OUTPUT_BUCKETS as u64)
            .checked_div(self.expected_count)
        {
            let b = q.min((OUTPUT_BUCKETS - 1) as u64) as u8;
            self.subject_buckets[subject_idx as usize] |= 1u8 << b;
        }
        let key_start = self.arena.len();
        self.arena.push_str(identity.logical_key());
        let ver_start = self.arena.len();
        self.arena.push_str(identity.version_id());
        self.rows.push(TargetRow {
            exec_key: (key_start as u32, identity.logical_key().len() as u32),
            exec_ver: (ver_start as u32, identity.version_id().len() as u32),
            subject_idx,
            inputs_start: inputs_start as u32,
            inputs_len: inputs_len as u16,
        });
        self.row_mem_bytes = self
            .row_mem_bytes
            .saturating_add(size_of::<TargetRow>())
            .saturating_add(inputs_len * size_of::<InputSlot>())
            .saturating_add(identity.logical_key().len() + identity.version_id().len());
        self.count += 1;
        if self.row_mem_bytes >= self.mem_limit {
            if let Some(root) = self.root.clone() {
                self.flush_spill(&root)?;
            } else {
                self.overflowed_without_root = true;
                return Err(Error::Limit("sealed targets memory"));
            }
        }
        Ok(())
    }

    fn intern_subject(&mut self, subject: &EvidenceRef, kind: u8) -> Result<u32> {
        let canon = subject.canonical_id_str();
        if let Some(&idx) = self.subject_map.get(canon) {
            return Ok(idx);
        }
        let local = subject
            .local_id()
            .ok_or(Error::Binding("archive subject identity"))?;
        let idx =
            u32::try_from(self.subjects.len()).map_err(|_| Error::Limit("archive subjects"))?;
        self.subjects.push(UniqueSubject {
            canonical_id: canon.to_owned(),
            kind,
            local_id: local.to_owned(),
        });
        self.subject_buckets.push(0);
        self.subject_map.insert(canon.to_owned(), idx);
        Ok(idx)
    }

    fn intern_parent(&mut self, parent: &EvidenceRef) -> Result<u32> {
        let canon = parent.canonical_id_str();
        if let Some(&idx) = self.parent_map.get(canon) {
            return Ok(idx);
        }
        let local = parent
            .local_id()
            .ok_or(Error::Binding("archive parent file identity"))?;
        let idx = u32::try_from(self.parents.len()).map_err(|_| Error::Limit("archive parents"))?;
        self.parents.push(UniqueParent {
            canonical_id: canon.to_owned(),
            file_entry_id: FileEntryId(local.to_owned()),
        });
        self.parent_map.insert(canon.to_owned(), idx);
        Ok(idx)
    }

    fn intern_other(&mut self, input: &EvidenceRef) -> Result<u32> {
        let key = input.canonical_id_str();
        if let Some(indices) = self.other_map.get(key) {
            for &idx in indices {
                if self.other_inputs[idx as usize] == *input {
                    return Ok(idx);
                }
            }
        }
        let idx =
            u32::try_from(self.other_inputs.len()).map_err(|_| Error::Limit("archive inputs"))?;
        self.other_inputs.push(input.clone());
        self.other_map.entry(key.to_owned()).or_default().push(idx);
        Ok(idx)
    }

    fn flush_spill(&mut self, root: &Path) -> Result<()> {
        if self.rows.is_empty() {
            return Ok(());
        }
        if self.spill.is_none() {
            let file: File = tempfile::tempfile_in(root).map_err(DbError::Io)?;
            self.spill = Some(TargetSpill {
                file,
                digest: Hasher::new(),
                bytes: 0,
                rows: 0,
            });
        }
        let spill = self.spill.as_mut().expect("target spill");
        let mut writer = BufWriter::with_capacity(SPILL_BUFFER_BYTES, &mut spill.file);
        for row in &self.rows {
            let buf = encode_target_row(&self.arena, &self.inputs, row);
            writer.write_all(&buf).map_err(DbError::Io)?;
            spill.digest.update(&buf);
            spill.bytes += buf.len() as u64;
            spill.rows += 1;
        }
        writer.flush().map_err(DbError::Io)?;
        self.rows.clear();
        self.inputs.clear();
        self.arena.clear();
        self.row_mem_bytes = 0;
        Ok(())
    }

    pub(super) fn take_subject_buckets(&mut self) -> Vec<u8> {
        if self.expected_count > 0 {
            return std::mem::take(&mut self.subject_buckets);
        }
        // Writer handoff (`for_writer`) never spills, so compute directly in memory.
        let mut buckets = vec![0u8; self.subjects.len()];
        let total = self.count.max(1);
        for (ordinal, row) in self.rows.iter().enumerate() {
            let b = (((ordinal as u64).saturating_mul(OUTPUT_BUCKETS as u64)) / total)
                .min((OUTPUT_BUCKETS - 1) as u64) as u8;
            buckets[row.subject_idx as usize] |= 1u8 << b;
        }
        buckets
    }

    pub(super) fn sorted_parent_indices(&self) -> Vec<u32> {
        let mut out: Vec<u32> = (0..self.parents.len() as u32).collect();
        out.sort_unstable_by(|&a, &b| {
            cmp_encoded_id(
                &self.parents[a as usize].canonical_id,
                &self.parents[b as usize].canonical_id,
            )
        });
        out
    }

    pub(super) fn sorted_subject_indices(&self) -> Vec<u32> {
        let mut out: Vec<u32> = (0..self.subjects.len() as u32).collect();
        out.sort_unstable_by(|&a, &b| {
            cmp_encoded_id(
                &self.subjects[a as usize].canonical_id,
                &self.subjects[b as usize].canonical_id,
            )
        });
        out
    }

    pub(super) fn into_reader(mut self) -> Result<TargetRowReader> {
        if self.spill.is_some() {
            let root = self.root.clone().expect("spill root");
            self.flush_spill(&root)?;
            let mut spill = self.spill.take().expect("target spill");
            spill.file.rewind().map_err(DbError::Io)?;
            return Ok(TargetRowReader::Spilled {
                reader: BufReader::with_capacity(SPILL_BUFFER_BYTES, spill.file),
                hasher: Box::new(Hasher::new()),
                expected_digest: *spill.digest.finalize().as_bytes(),
                expected_bytes: spill.bytes,
                observed_bytes: 0,
                remaining: spill.rows,
                generation: self.generation,
                subjects: self.subjects,
                parents: self.parents,
                other_inputs: self.other_inputs,
            });
        }
        Ok(TargetRowReader::InMemory {
            pos: 0,
            arena: self.arena,
            rows: self.rows,
            inputs: self.inputs,
            generation: self.generation,
            subjects: self.subjects,
            parents: self.parents,
            other_inputs: self.other_inputs,
        })
    }
}
