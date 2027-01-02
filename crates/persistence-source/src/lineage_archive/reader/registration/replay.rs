use std::{
    cell::RefCell,
    collections::HashSet,
    fs::File,
    io::{BufReader, Read, Seek},
    time::{Duration, Instant},
};

use blake3::Hasher;
use domain::evidence_lineage::{
    AssertionIdentity, EvidenceKind, EvidenceRef, ExecutionEvidenceLink, GenerationRef,
};
use domain::{ArtifactId, FileEntryId, TimelineEventId};
use persistence_sqlite::repositories::{
    ArchiveRegistrationInput, ArchivedOutputAssertion, VerifiedArchiveRecords,
};
use persistence_sqlite::DbError;

use super::batch::{DictEntry, DictRow, RegistrationBatchFrame};
use super::{
    codec, Error, PreparedRow, Result, BUFFER_BYTES, MAX_ROW_BYTES, REGISTRATION_TRACE_INTERVAL,
};

/// Materialized in-memory batch holding restored `EvidenceRef`s so replay inside
/// the SQLite write transaction performs zero BLAKE3 hashing and zero disk I/O.
pub(in crate::lineage_archive::reader) struct InMemoryBatchFrame {
    pub(super) dict: Vec<EvidenceRef>,
    pub(super) rows: Vec<DictRow>,
}

impl InMemoryBatchFrame {
    pub(super) fn from_frame(
        frame: RegistrationBatchFrame,
        generation: &GenerationRef,
    ) -> Result<Self> {
        let mut dict = Vec::with_capacity(frame.dict.len());
        let mut seen = HashSet::with_capacity(frame.dict.len());
        for entry in frame.dict {
            let reference = restore_dict_entry(entry, generation)?;
            if !seen.insert(reference.canonical_id_str().to_owned()) {
                return Err(Error::Conflict("archive registration dictionary duplicate"));
            }
            dict.push(reference);
        }
        for row in &frame.rows {
            let subject = dict
                .get(row.subject_idx as usize)
                .ok_or(Error::Conflict("archive registration dictionary bounds"))?;
            if !matches!(
                subject.kind(),
                EvidenceKind::Artifact | EvidenceKind::Timeline
            ) {
                return Err(Error::Binding("processing archive evidence"));
            }
        }
        Ok(Self {
            dict,
            rows: frame.rows,
        })
    }

    fn materialize(&self) -> Vec<PreparedRow> {
        self.rows
            .iter()
            .map(|row| {
                let execution_subject = self.dict[row.exec_idx as usize].clone();
                let subject = self.dict[row.subject_idx as usize].clone();
                let fixed_inputs: Vec<EvidenceRef> = row
                    .inputs
                    .iter()
                    .map(|&idx| self.dict[idx as usize].clone())
                    .collect();
                let historical_outputs = row.outputs.as_ref().map(|outputs| {
                    outputs
                        .iter()
                        .map(|out| ArchivedOutputAssertion {
                            assertion: self.dict[out.assertion_idx as usize].clone(),
                            subject: subject.clone(),
                            fixed_inputs: match &out.inputs {
                                Some(indices) => indices
                                    .iter()
                                    .map(|&idx| self.dict[idx as usize].clone())
                                    .collect(),
                                None => fixed_inputs.clone(),
                            },
                            relation: out.relation,
                            ledger_sequence: out.ledger_sequence,
                        })
                        .collect()
                });
                PreparedRow {
                    execution_subject,
                    subject,
                    fixed_inputs,
                    historical_parents: row.historical_parents.clone(),
                    historical_outputs,
                }
            })
            .collect()
    }
}

fn restore_dict_entry(entry: DictEntry, generation: &GenerationRef) -> Result<EvidenceRef> {
    Ok(match entry {
        DictEntry::File(id) => EvidenceRef::file(generation.clone(), FileEntryId(id))?,
        DictEntry::Artifact(id) => EvidenceRef::artifact(generation.clone(), ArtifactId(id))?,
        DictEntry::Timeline(id) => EvidenceRef::timeline(generation.clone(), TimelineEventId(id))?,
        DictEntry::Source => EvidenceRef::source_revision(generation.source_revision().clone())?,
        DictEntry::Assertion(key, ver) => {
            EvidenceRef::assertion(AssertionIdentity::new(generation.case_id(), key, ver)?)?
        }
        DictEntry::Other(reference) => *reference,
    })
}

fn with_materialized_inputs(
    rows: &[PreparedRow],
    visit: &mut dyn FnMut(&[ArchiveRegistrationInput<'_>]) -> Result<()>,
) -> Result<()> {
    let inputs: Vec<_> = rows.iter().map(PreparedRow::input).collect();
    visit(&inputs)
}

pub(in crate::lineage_archive::reader) enum VerifiedStorage {
    InMemory {
        batches: Vec<InMemoryBatchFrame>,
        total_bytes: u64,
    },
    Spilled {
        file: RefCell<File>,
        digest: [u8; 32],
        bytes: u64,
        batch_count: u64,
    },
}

pub(in crate::lineage_archive::reader) struct VerifiedRegistration {
    pub(super) storage: VerifiedStorage,
    pub(super) execution: Option<ExecutionEvidenceLink>,
    pub(super) count: u64,
    pub(super) dict_entries: u64,
    pub(super) raw_ref_uses: u64,
}

impl VerifiedArchiveRecords for VerifiedRegistration {
    fn execution(&self) -> Option<&ExecutionEvidenceLink> {
        self.execution.as_ref()
    }

    fn visit_batches(
        &self,
        visit: &mut dyn FnMut(&[ArchiveRegistrationInput<'_>]) -> Result<()>,
    ) -> Result<()> {
        let profile = tracing::enabled!(target: "meow_import_postprocess", tracing::Level::TRACE);
        let (spilled, batches, bytes, spill_bytes, replay_ns, decode_ns, validation_ns) =
            match &self.storage {
                VerifiedStorage::InMemory {
                    batches,
                    total_bytes,
                } => {
                    let (replay_ns, validation_ns) =
                        self.visit_in_memory(batches, profile, visit)?;
                    (
                        false,
                        batches.len() as u64,
                        *total_bytes,
                        0u64,
                        replay_ns,
                        0u64,
                        validation_ns,
                    )
                }
                VerifiedStorage::Spilled {
                    file,
                    digest,
                    bytes,
                    batch_count,
                } => {
                    let (replay_ns, decode_ns, validation_ns) =
                        self.visit_spilled(file, *digest, *bytes, *batch_count, profile, visit)?;
                    (
                        true,
                        *batch_count,
                        *bytes,
                        *bytes,
                        replay_ns,
                        decode_ns,
                        validation_ns,
                    )
                }
            };
        tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveRegistrationInputs",
            facts = self.count, batches, spilled, dict_entries = self.dict_entries,
            raw_refs = self.raw_ref_uses, spill_bytes, bytes,
            replay_ns, decode_ns, validation_ns,
            "replayed verified archive registration inputs");
        Ok(())
    }
}

impl VerifiedRegistration {
    fn visit_in_memory(
        &self,
        batches: &[InMemoryBatchFrame],
        profile: bool,
        visit: &mut dyn FnMut(&[ArchiveRegistrationInput<'_>]) -> Result<()>,
    ) -> Result<(u64, u64)> {
        let mut replay_elapsed = Duration::ZERO;
        let mut validation_elapsed = Duration::ZERO;
        let mut replayed_facts = 0u64;
        let mut next_trace = REGISTRATION_TRACE_INTERVAL;
        for frame in batches {
            let mat_start = profile.then(Instant::now);
            let rows = frame.materialize();
            if let Some(start) = mat_start {
                replay_elapsed += start.elapsed();
            }
            let val_start = profile.then(Instant::now);
            with_materialized_inputs(&rows, visit)?;
            if let Some(start) = val_start {
                validation_elapsed += start.elapsed();
            }
            replayed_facts += rows.len() as u64;
            maybe_trace_progress(
                profile,
                replayed_facts,
                self.count,
                &mut next_trace,
                replay_elapsed,
                validation_elapsed,
            );
        }
        Ok((
            replay_elapsed.as_nanos() as u64,
            validation_elapsed.as_nanos() as u64,
        ))
    }

    fn visit_spilled(
        &self,
        file: &RefCell<File>,
        expected_digest: [u8; 32],
        expected_bytes: u64,
        batch_count: u64,
        profile: bool,
        visit: &mut dyn FnMut(&[ArchiveRegistrationInput<'_>]) -> Result<()>,
    ) -> Result<(u64, u64, u64)> {
        let generation = self
            .execution
            .as_ref()
            .ok_or(Error::Binding("archive execution binding"))?
            .verification()
            .receipt()
            .generation();
        let mut file = file.borrow_mut();
        file.rewind().map_err(DbError::Io)?;
        let mut reader = BufReader::with_capacity(BUFFER_BYTES, &mut *file);
        let mut digest = Hasher::new();
        let mut frame_buf = Vec::new();
        let mut observed_bytes = 0u64;
        let mut observed_rows = 0u64;
        let mut replay_elapsed = Duration::ZERO;
        let mut decode_elapsed = Duration::ZERO;
        let mut validation_elapsed = Duration::ZERO;
        let mut next_trace = REGISTRATION_TRACE_INTERVAL;
        for _ in 0..batch_count {
            let io_start = profile.then(Instant::now);
            let mut size = [0u8; 4];
            reader.read_exact(&mut size).map_err(DbError::Io)?;
            let length = u32::from_le_bytes(size) as usize;
            if length == 0 || length > MAX_ROW_BYTES {
                return Err(Error::Conflict("archive registration row"));
            }
            frame_buf.resize(length, 0);
            reader.read_exact(&mut frame_buf).map_err(DbError::Io)?;
            observed_bytes = observed_bytes.saturating_add((size.len() + length) as u64);
            digest.update(&size);
            digest.update(&frame_buf);
            if let Some(start) = io_start {
                replay_elapsed += start.elapsed();
            }
            let dec_start = profile.then(Instant::now);
            let frame = codec::decode_frame(&frame_buf, generation)?;
            let rows = frame.materialize();
            if let Some(start) = dec_start {
                decode_elapsed += start.elapsed();
            }
            let val_start = profile.then(Instant::now);
            with_materialized_inputs(&rows, visit)?;
            if let Some(start) = val_start {
                validation_elapsed += start.elapsed();
            }
            observed_rows = observed_rows.saturating_add(rows.len() as u64);
            maybe_trace_progress(
                profile,
                observed_rows,
                self.count,
                &mut next_trace,
                replay_elapsed,
                validation_elapsed,
            );
        }
        let observed = *digest.finalize().as_bytes();
        if observed_rows != self.count
            || observed != expected_digest
            || observed_bytes != expected_bytes
            || reader.read(&mut [0]).map_err(DbError::Io)? != 0
        {
            return Err(Error::Conflict("archive registration spill"));
        }
        Ok((
            replay_elapsed.as_nanos() as u64,
            decode_elapsed.as_nanos() as u64,
            validation_elapsed.as_nanos() as u64,
        ))
    }
}

fn maybe_trace_progress(
    profile: bool,
    replayed_facts: u64,
    total_facts: u64,
    next_trace: &mut u64,
    replay_elapsed: Duration,
    validation_elapsed: Duration,
) {
    if profile && replayed_facts >= *next_trace {
        tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveRegistrationProgress",
            facts = replayed_facts, total_facts,
            replay_ns = replay_elapsed.as_nanos() as u64,
            validation_ns = validation_elapsed.as_nanos() as u64,
            "archive registration validation in progress");
        *next_trace += REGISTRATION_TRACE_INTERVAL;
    }
}
