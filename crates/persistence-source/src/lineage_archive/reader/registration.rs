use super::super::{Error, NativeRecord, Result};
use blake3::Hasher;
use domain::evidence_lineage::{EvidenceKind, EvidenceRef, ExecutionEvidenceLink};
use persistence_sqlite::repositories::{
    ArchiveRegistrationInput, ArchiveSubjectLookup, ArchivedOutputAssertion,
    ArchivedSubjectInspect, VerifiedArchiveRecords,
};
use persistence_sqlite::DbError;
use serde::Deserialize;
use std::{
    cell::RefCell,
    fs::File,
    io::{BufReader, BufWriter, Read, Seek, Write},
    path::Path,
};

pub(super) mod budget;
mod row;

const MAX_ROW_BYTES: usize = persistence_sqlite::repositories::MAX_LINEAGE_PAGE_BYTES as usize;
const BUFFER_BYTES: usize = 64 * 1024;
pub(super) const REGISTRATION_BATCH_ROWS: usize = 256;
pub(super) const REGISTRATION_BATCH_BYTES: usize = 1024 * 1024;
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

struct PreparedRow {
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

pub(super) struct RegistrationWriter {
    file: BufWriter<File>,
    digest: Hasher,
    count: u64,
    bytes: u64,
    row: Vec<u8>,
    execution: Option<ExecutionEvidenceLink>,
}

impl RegistrationWriter {
    pub(super) fn open(root: &Path) -> Result<Self> {
        Ok(Self {
            file: BufWriter::with_capacity(
                BUFFER_BYTES,
                tempfile::tempfile_in(root).map_err(DbError::Io)?,
            ),
            digest: Hasher::new(),
            count: 0,
            bytes: 0,
            row: Vec::new(),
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
        if let Some(expected) = &self.execution {
            // A record's assertion is row-specific; the execution authority is not.
            // ExecutionEvidenceLink has already validated each link's own identity.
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
        row::encode(&mut self.row, record, historical_parents, archived)?;
        self.write_encoded_row()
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
        row::encode_compact(
            &mut self.row,
            generation,
            exec_key,
            exec_ver,
            subject_kind,
            subject_local,
            slots,
            parents,
            other_inputs,
            historical_parents,
            archived,
            output_gens,
        )?;
        self.write_encoded_row()
    }

    fn write_encoded_row(&mut self) -> Result<()> {
        if self.row.len() > MAX_ROW_BYTES {
            return Err(Error::Limit("archive registration row"));
        }
        let length = (self.row.len() as u32).to_le_bytes();
        self.file.write_all(&length).map_err(DbError::Io)?;
        self.file.write_all(&self.row).map_err(DbError::Io)?;
        self.digest.update(&length);
        self.digest.update(&self.row);
        self.count += 1;
        self.bytes += (length.len() + self.row.len()) as u64;
        Ok(())
    }

    pub(super) fn finish(mut self, expected: u64) -> Result<VerifiedRegistration> {
        if self.count != expected {
            return Err(Error::Conflict("archive registration count"));
        }
        self.file.flush().map_err(DbError::Io)?;
        let file = self
            .file
            .into_inner()
            .map_err(|error| DbError::Io(error.into_error()))?;
        Ok(VerifiedRegistration {
            file: RefCell::new(file),
            count: self.count,
            execution: self.execution,
            bytes: self.bytes,
            digest: *self.digest.finalize().as_bytes(),
        })
    }
}

pub(super) struct VerifiedRegistration {
    file: RefCell<File>,
    execution: Option<ExecutionEvidenceLink>,
    digest: [u8; 32],
    count: u64,
    bytes: u64,
}

impl VerifiedArchiveRecords for VerifiedRegistration {
    fn execution(&self) -> Option<&ExecutionEvidenceLink> {
        self.execution.as_ref()
    }

    fn visit_batches(
        &self,
        visit: &mut dyn FnMut(&[ArchiveRegistrationInput<'_>]) -> Result<()>,
    ) -> Result<()> {
        let mut file = self.file.borrow_mut();
        file.rewind().map_err(DbError::Io)?;
        let mut reader = BufReader::with_capacity(BUFFER_BYTES, &mut *file);
        let mut digest = Hasher::new();
        let mut row = Vec::new();
        let mut batch = Vec::with_capacity(REGISTRATION_BATCH_ROWS);
        let mut batch_bytes = 0;
        let profile = tracing::enabled!(target: "meow_import_postprocess", tracing::Level::TRACE);
        let mut replay_elapsed = std::time::Duration::ZERO;
        let mut validation_elapsed = std::time::Duration::ZERO;
        let mut replay_started = profile.then(std::time::Instant::now);
        let mut replayed_facts = 0;
        let mut observed_bytes = 0u64;
        let mut next_trace = REGISTRATION_TRACE_INTERVAL;
        let mut validate = |batch: &mut Vec<PreparedRow>| {
            if let Some(start) = replay_started {
                replay_elapsed += start.elapsed();
            }
            let rows: Vec<_> = batch.iter().map(PreparedRow::input).collect();
            let started = profile.then(std::time::Instant::now);
            let result = visit(&rows);
            if let Some(start) = started {
                validation_elapsed += start.elapsed();
            }
            if profile && result.is_ok() {
                replayed_facts += batch.len() as u64;
                if replayed_facts >= next_trace {
                    tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveRegistrationProgress",
                        facts = replayed_facts, total_facts = self.count,
                        replay_ns = replay_elapsed.as_nanos() as u64,
                        validation_ns = validation_elapsed.as_nanos() as u64,
                        "archive registration validation in progress");
                    next_trace += REGISTRATION_TRACE_INTERVAL;
                }
            }
            replay_started = profile.then(std::time::Instant::now);
            batch.clear();
            result
        };
        for _ in 0..self.count {
            let mut size = [0; 4];
            reader.read_exact(&mut size).map_err(DbError::Io)?;
            let length = u32::from_le_bytes(size) as usize;
            if length == 0 || length > MAX_ROW_BYTES {
                return Err(Error::Conflict("archive registration row"));
            }
            row.resize(length, 0);
            reader.read_exact(&mut row).map_err(DbError::Io)?;
            observed_bytes += (size.len() + length) as u64;
            digest.update(&size);
            digest.update(&row);
            let generation = self
                .execution
                .as_ref()
                .ok_or(Error::Binding("archive execution binding"))?
                .verification()
                .receipt()
                .generation();
            let (record, expanded) = row::decode(&row, generation)?;
            let cost = expanded.max(length);
            if !batch.is_empty() && batch_bytes + cost > REGISTRATION_BATCH_BYTES {
                validate(&mut batch)?;
                batch_bytes = 0;
            }
            batch.push(record);
            batch_bytes += cost;
            if batch.len() == REGISTRATION_BATCH_ROWS {
                validate(&mut batch)?;
                batch_bytes = 0;
            }
        }
        let observed = *digest.finalize().as_bytes();
        if observed != self.digest
            || observed_bytes != self.bytes
            || reader.read(&mut [0]).map_err(DbError::Io)? != 0
        {
            return Err(Error::Conflict("archive registration spill"));
        }
        if !batch.is_empty() {
            validate(&mut batch)?;
        }
        if let Some(start) = replay_started {
            replay_elapsed += start.elapsed();
        }
        tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveRegistrationInputs",
            facts = self.count, bytes = self.bytes, replay_ns = replay_elapsed.as_nanos() as u64,
            validation_ns = validation_elapsed.as_nanos() as u64,
            "replayed verified archive registration inputs");
        Ok(())
    }
}

#[cfg(test)]
#[path = "../../../tests/unit/lineage_archive_registration_spill.rs"]
mod tests;
