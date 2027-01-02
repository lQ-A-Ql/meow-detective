use super::super::{Error, NativeRecord, Result};
use blake3::Hasher;
use domain::evidence_lineage::{EvidenceKind, EvidenceRef, ExecutionEvidenceLink};
use persistence_sqlite::repositories::{
    ArchiveRegistrationInput, ArchiveSubjectLookup, ArchivedOutputAssertion, ArchivedSubjectInspect,
};
use persistence_sqlite::DbError;
use serde::Deserialize;
use std::{
    cell::RefCell,
    fs::File,
    io::{BufWriter, Write},
    path::{Path, PathBuf},
};

mod batch;
mod batch_cost;
pub(super) mod budget;
mod codec;
mod replay;

use batch::BatchBuilder;
pub(super) use replay::{InMemoryBatchFrame, VerifiedRegistration, VerifiedStorage};

const MAX_ROW_BYTES: usize = persistence_sqlite::repositories::MAX_LINEAGE_PAGE_BYTES as usize;
const BUFFER_BYTES: usize = 64 * 1024;
pub(super) const REGISTRATION_BATCH_ROWS: usize = 256;
pub(super) const REGISTRATION_BATCH_BYTES: usize = 1024 * 1024;
pub(super) const DEFAULT_IN_MEMORY_BUDGET: usize = 16 * 1024 * 1024;
const REGISTRATION_TRACE_INTERVAL: u64 = 16_384;

pub(super) trait RegistrationInput {
    fn execution(&self) -> &ExecutionEvidenceLink;
    fn subject(&self) -> &EvidenceRef;
    fn fixed_inputs(&self) -> &[EvidenceRef];
}

impl RegistrationInput for NativeRecord {
    fn execution(&self) -> &ExecutionEvidenceLink {
        &self.execution
    }
    fn subject(&self) -> &EvidenceRef {
        &self.version.definition().subject
    }
    fn fixed_inputs(&self) -> &[EvidenceRef] {
        &self.version.definition().fixed_inputs
    }
}

#[derive(Deserialize)]
pub(super) struct RegistrationRecord {
    execution: ExecutionEvidenceLink,
    version: RegistrationVersion,
}

#[derive(Deserialize)]
struct RegistrationVersion {
    definition: RegistrationDefinition,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RegistrationDefinition {
    subject: EvidenceRef,
    fixed_inputs: Vec<EvidenceRef>,
}

impl RegistrationInput for RegistrationRecord {
    fn execution(&self) -> &ExecutionEvidenceLink {
        &self.execution
    }
    fn subject(&self) -> &EvidenceRef {
        &self.version.definition.subject
    }
    fn fixed_inputs(&self) -> &[EvidenceRef] {
        &self.version.definition.fixed_inputs
    }
}

pub(super) fn decode_registration_record(
    seal: &persistence_sqlite::repositories::ArchiveSeal,
    value: &[u8],
) -> Result<RegistrationRecord> {
    let record: RegistrationRecord = serde_json::from_slice(value)?;
    if record.execution.verification().receipt().id() != seal.receipt_id {
        return Err(Error::Conflict("archive execution receipt"));
    }
    Ok(record)
}

pub(super) fn verify_namespace_receipt(
    seal: &persistence_sqlite::repositories::ArchiveSeal,
    value: &[u8],
) -> Result<()> {
    let record = super::super::scan::decode_record(seal, value)?;
    let receipt = record.execution.verification().receipt();
    let source = receipt.generation().source_revision();
    if source.source_id != seal.source_id || source.revision != seal.revision {
        return Err(Error::Binding("archive namespace source"));
    }
    Ok(())
}

pub(super) struct PreparedRow {
    execution_subject: EvidenceRef,
    subject: EvidenceRef,
    fixed_inputs: Vec<EvidenceRef>,
    historical_parents: Vec<bool>,
    historical_outputs: Option<Vec<ArchivedOutputAssertion>>,
}

impl PreparedRow {
    fn input(&self) -> ArchiveRegistrationInput<'_> {
        ArchiveRegistrationInput {
            execution_subject: &self.execution_subject,
            subject: &self.subject,
            fixed_inputs: &self.fixed_inputs,
            historical_parents: &self.historical_parents,
            historical_outputs: self.historical_outputs.as_deref(),
        }
    }
}

enum WriterStorage {
    InMemory {
        batches: Vec<InMemoryBatchFrame>,
        live_bytes: usize,
        budget: usize,
    },
    Spilled {
        file: BufWriter<File>,
        digest: Box<Hasher>,
        bytes: u64,
        batch_count: u64,
        frame_buf: Vec<u8>,
    },
}

pub(super) struct RegistrationWriter {
    root: PathBuf,
    storage: WriterStorage,
    builder: BatchBuilder,
    count: u64,
    dict_entries: u64,
    raw_ref_uses: u64,
    execution: Option<ExecutionEvidenceLink>,
}

impl RegistrationWriter {
    pub(super) fn open(root: &Path) -> Result<Self> {
        Self::with_budget(root, DEFAULT_IN_MEMORY_BUDGET)
    }

    pub(super) fn with_budget(root: &Path, in_memory_budget: usize) -> Result<Self> {
        Ok(Self {
            root: root.to_owned(),
            storage: WriterStorage::InMemory {
                batches: Vec::new(),
                live_bytes: 0,
                budget: in_memory_budget,
            },
            builder: BatchBuilder::default(),
            count: 0,
            dict_entries: 0,
            raw_ref_uses: 0,
            execution: None,
        })
    }

    pub(super) fn push_batch<R: RegistrationInput>(
        &mut self,
        records: &[R],
        published_parents: &mut dyn FnMut(&[&EvidenceRef]) -> Result<Vec<bool>>,
        inspect: &mut ArchiveSubjectLookup<'_>,
    ) -> Result<()> {
        if records.is_empty() {
            return Ok(());
        }
        let subjects: Vec<_> = records.iter().map(RegistrationInput::subject).collect();
        let inspections = match inspect(&subjects) {
            Err(Error::Limit(budget::EXPANSION_LIMIT)) if records.len() > 1 => {
                let (left, right) = records.split_at(records.len() / 2);
                self.push_batch(left, published_parents, inspect)?;
                return self.push_batch(right, published_parents, inspect);
            }
            result => result?,
        };
        let parents = records
            .iter()
            .flat_map(|record| {
                let generation = record.execution().verification().receipt().generation();
                record.fixed_inputs().iter().filter(move |parent| {
                    parent.kind() == EvidenceKind::File && parent.generation() == Some(generation)
                })
            })
            .collect::<Vec<_>>();
        let answers = published_parents(&parents)?;
        if answers.len() != parents.len() {
            return Err(Error::Conflict("archive parent proof count"));
        }
        let mut answers = answers.into_iter();
        for record in records {
            let inspected = inspections.get(record.subject().canonical_id_str());
            self.push(record, inspected, &mut |_| {
                answers
                    .next()
                    .ok_or(Error::Conflict("archive parent proof count"))
            })?;
        }
        Ok(())
    }

    fn push<R: RegistrationInput>(
        &mut self,
        record: &R,
        inspected: Option<&ArchivedSubjectInspect>,
        published_parent: &mut dyn FnMut(&EvidenceRef) -> Result<bool>,
    ) -> Result<()> {
        let link = record.execution();
        self.bind_execution(link)?;
        let subject = record.subject();
        let fixed_inputs = record.fixed_inputs();
        if !matches!(
            subject.kind(),
            EvidenceKind::Artifact | EvidenceKind::Timeline
        ) {
            return Err(Error::Binding("processing archive evidence"));
        }
        let generation = link.verification().receipt().generation();
        let historical_parents = fixed_inputs
            .iter()
            .map(|parent| {
                if parent.kind() == EvidenceKind::File && parent.generation() == Some(generation) {
                    published_parent(parent)
                } else {
                    Ok(false)
                }
            })
            .collect::<Result<Vec<_>>>()?;
        let archived = match inspected {
            Some(ArchivedSubjectInspect {
                matched_reference: Some(previous),
                outputs,
            }) => {
                if previous != subject {
                    return Err(Error::Conflict("reference body"));
                }
                Some(outputs.as_slice())
            }
            _ => None,
        };
        if !self
            .builder
            .try_push_record(record, &historical_parents, archived)?
        {
            self.flush_builder()?;
            let pushed = self
                .builder
                .try_push_record(record, &historical_parents, archived)?;
            debug_assert!(pushed);
        }
        self.count += 1;
        Ok(())
    }

    fn bind_execution(&mut self, link: &ExecutionEvidenceLink) -> Result<()> {
        if let Some(expected) = &self.execution {
            // A record's assertion is row-specific; the execution authority is not.
            if link.subject().case_id() != expected.subject().case_id()
                || link.run_id() != expected.run_id()
                || link.work_key() != expected.work_key()
                || link.attempt() != expected.attempt()
                || link.verification().receipt() != expected.verification().receipt()
            {
                return Err(Error::Conflict("archive execution binding"));
            }
        } else {
            self.execution = Some(link.clone());
        }
        Ok(())
    }

    pub(super) fn set_execution(&mut self, execution: ExecutionEvidenceLink) -> Result<()> {
        if self.execution.is_some() {
            return Err(Error::Conflict("archive execution binding"));
        }
        self.execution = Some(execution);
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn push_compact_row(
        &mut self,
        generation: &domain::evidence_lineage::GenerationRef,
        exec_key: &str,
        exec_ver: &str,
        subject_kind: u8,
        subject_local: &str,
        slots: &[super::verification::demand::InputSlot],
        parents: &[super::verification::demand::UniqueParent],
        other_inputs: &[EvidenceRef],
        historical_parents: Vec<bool>,
        archived: Option<&[super::verification::demand_outputs::CompactOutput]>,
        output_gens: &[domain::evidence_lineage::GenerationRef],
    ) -> Result<()> {
        if !self.builder.try_push_compact(
            generation,
            exec_key,
            exec_ver,
            subject_kind,
            subject_local,
            slots,
            parents,
            other_inputs,
            &historical_parents,
            archived,
            output_gens,
        )? {
            self.flush_builder()?;
            let pushed = self.builder.try_push_compact(
                generation,
                exec_key,
                exec_ver,
                subject_kind,
                subject_local,
                slots,
                parents,
                other_inputs,
                &historical_parents,
                archived,
                output_gens,
            )?;
            debug_assert!(pushed);
        }
        self.count += 1;
        Ok(())
    }

    fn flush_builder(&mut self) -> Result<()> {
        if self.builder.is_empty() {
            return Ok(());
        }
        let frame = self.builder.finish();
        self.dict_entries = self.dict_entries.saturating_add(frame.dict.len() as u64);
        self.raw_ref_uses = self.raw_ref_uses.saturating_add(frame.raw_ref_uses);
        let should_spill = match &self.storage {
            WriterStorage::InMemory {
                live_bytes, budget, ..
            } => live_bytes.saturating_add(frame.live_bytes) > *budget,
            WriterStorage::Spilled { .. } => false,
        };
        if should_spill {
            let generation = self
                .execution
                .as_ref()
                .ok_or(Error::Binding("archive execution binding"))?
                .verification()
                .receipt()
                .generation()
                .clone();
            let WriterStorage::InMemory { batches, .. } = std::mem::replace(
                &mut self.storage,
                WriterStorage::Spilled {
                    file: BufWriter::with_capacity(
                        BUFFER_BYTES,
                        tempfile::tempfile_in(&self.root).map_err(DbError::Io)?,
                    ),
                    digest: Box::new(Hasher::new()),
                    bytes: 0,
                    batch_count: 0,
                    frame_buf: Vec::new(),
                },
            ) else {
                unreachable!()
            };
            for buffered in &batches {
                self.write_spilled(|buf| {
                    codec::encode_in_memory_frame(buf, buffered, &generation)
                })?;
            }
        }
        match &mut self.storage {
            WriterStorage::InMemory {
                batches,
                live_bytes,
                ..
            } => {
                let generation = self
                    .execution
                    .as_ref()
                    .ok_or(Error::Binding("archive execution binding"))?
                    .verification()
                    .receipt()
                    .generation()
                    .clone();
                *live_bytes = live_bytes.saturating_add(frame.live_bytes);
                batches.push(InMemoryBatchFrame::from_frame(frame, &generation)?);
            }
            WriterStorage::Spilled { .. } => {
                self.write_spilled(|buf| codec::encode_frame(buf, &frame))?;
            }
        }
        Ok(())
    }

    fn write_spilled(&mut self, encode: impl FnOnce(&mut Vec<u8>) -> Result<()>) -> Result<()> {
        let WriterStorage::Spilled {
            file,
            digest,
            bytes,
            batch_count,
            frame_buf,
        } = &mut self.storage
        else {
            unreachable!()
        };
        encode(frame_buf)?;
        if frame_buf.len() > MAX_ROW_BYTES {
            return Err(Error::Limit("archive registration row"));
        }
        let len = (frame_buf.len() as u32).to_le_bytes();
        file.write_all(&len).map_err(DbError::Io)?;
        file.write_all(frame_buf).map_err(DbError::Io)?;
        digest.update(&len);
        digest.update(frame_buf);
        *bytes = bytes.saturating_add((len.len() + frame_buf.len()) as u64);
        *batch_count += 1;
        Ok(())
    }

    pub(super) fn finish(mut self, expected: u64) -> Result<VerifiedRegistration> {
        if self.count != expected {
            return Err(Error::Conflict("archive registration count"));
        }
        self.flush_builder()?;
        let storage = match self.storage {
            WriterStorage::InMemory {
                batches,
                live_bytes,
                ..
            } => VerifiedStorage::InMemory {
                batches,
                total_bytes: live_bytes as u64,
            },
            WriterStorage::Spilled {
                mut file,
                digest,
                bytes,
                batch_count,
                ..
            } => {
                file.flush().map_err(DbError::Io)?;
                let file = file
                    .into_inner()
                    .map_err(|error| DbError::Io(error.into_error()))?;
                VerifiedStorage::Spilled {
                    file: RefCell::new(file),
                    digest: *digest.finalize().as_bytes(),
                    bytes,
                    batch_count,
                }
            }
        };
        Ok(VerifiedRegistration {
            storage,
            execution: self.execution,
            count: self.count,
            dict_entries: self.dict_entries,
            raw_ref_uses: self.raw_ref_uses,
        })
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/lineage_archive_registration_spill.rs"]
mod tests;
