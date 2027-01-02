use std::{
    rc::Rc,
    sync::{atomic::AtomicBool, Arc},
    time::Instant,
};

use domain::evidence_lineage::EvidenceRef;
use persistence_fjall::{SourceReadSnapshot, SourceStore};
use persistence_sqlite::repositories::{
    ArchiveCommitProof, ArchiveRecordVerification, ArchiveSeal, ArchiveSubjectLookup,
    VerifiedArchive, VerifiedArchiveRecords,
};

use super::super::scan::{IndexVerification, RecordScan};
use super::{
    registration, scratch::check_cancel, validate_seal, verified_cache::VerifiedIndexCache, Error,
    Reader, Result,
};

struct CommitProof {
    store: Arc<SourceStore>,
    epoch: u64,
}

impl ArchiveCommitProof for CommitProof {
    fn hold_for_commit(&self) -> Result<std::sync::RwLockReadGuard<'_, u64>> {
        let guard = self
            .store
            .database()
            .hold_meta_epoch()
            .map_err(super::storage_error)?;
        if *guard != self.epoch {
            return Err(Error::Conflict("verified archive storage changed"));
        }
        Ok(guard)
    }
}

pub(super) struct Verification {
    seal: ArchiveSeal,
    store: Arc<SourceStore>,
    snapshot: SourceReadSnapshot,
    epoch: u64,
    records: Option<RecordScan>,
    indexes: IndexVerification,
    verified: Rc<VerifiedIndexCache>,
    writer: Option<registration::RegistrationWriter>,
    timing: Timing,
}

#[derive(Default)]
struct Timing {
    decode: u128,
    prepare: u128,
    records: u128,
    indexes: u128,
    inspect: u128,
    inspected: usize,
}

impl Verification {
    pub(super) fn start(reader: &Reader, seal: &ArchiveSeal) -> Result<Self> {
        let (epoch, snapshot) = reader.store.database().read_meta_snapshot();
        validate_seal(&snapshot, seal)?;
        Ok(Self {
            seal: seal.clone(),
            store: Arc::clone(&reader.store),
            snapshot,
            epoch,
            records: Some(RecordScan::default()),
            indexes: IndexVerification::default(),
            verified: Rc::clone(&reader.verified_indexes),
            writer: match seal.kind.as_str() {
                "native-processing" => Some(registration::RegistrationWriter::open(&reader.root)?),
                "namespace" => None,
                _ => return Err(Error::Binding("archive kind")),
            },
            timing: Timing::default(),
        })
    }

    fn advance_records(
        &mut self,
        cancel: &AtomicBool,
        until: Option<Instant>,
        published: &mut dyn FnMut(&[&EvidenceRef]) -> Result<Vec<bool>>,
        subjects: &mut ArchiveSubjectLookup<'_>,
    ) -> Result<bool> {
        let Some(scan) = &mut self.records else {
            return Ok(true);
        };
        let Some(writer) = self.writer.as_mut() else {
            let done = scan.advance(&self.snapshot, &self.seal, until, |_, value| {
                check_cancel(cancel)?;
                let record = super::super::scan::decode_record(&self.seal, value)?;
                let receipt = record.execution.verification().receipt();
                let source = receipt.generation().source_revision();
                if source.source_id != self.seal.source_id || source.revision != self.seal.revision
                {
                    return Err(Error::Binding("archive namespace source"));
                }
                Ok(())
            })?;
            if done {
                self.records = None;
            }
            return Ok(done);
        };
        let profile = tracing::enabled!(target: "meow_import_postprocess", tracing::Level::TRACE);
        let started = profile.then(Instant::now);
        let mut records = Vec::new();
        let mut bytes = 0;
        let mut flush = |batch: &mut Vec<registration::RegistrationRecord>| {
            check_cancel(cancel)?;
            let start = profile.then(Instant::now);
            writer.push_batch(batch, published, &mut |references| {
                let began = Instant::now();
                let inspected = subjects(references)?;
                self.timing.inspect += began.elapsed().as_nanos();
                self.timing.inspected += inspected.len();
                Ok(inspected)
            })?;
            if let Some(start) = start {
                self.timing.prepare += start.elapsed().as_nanos();
            }
            batch.clear();
            Ok::<_, Error>(())
        };
        let done = scan.advance(&self.snapshot, &self.seal, until, |_, value| {
            check_cancel(cancel)?;
            if !records.is_empty()
                && (records.len() == registration::REGISTRATION_BATCH_ROWS
                    || bytes + value.len() > registration::REGISTRATION_BATCH_BYTES)
            {
                flush(&mut records)?;
                bytes = 0;
            }
            let start = profile.then(Instant::now);
            records.push(registration::decode_registration_record(&self.seal, value)?);
            if let Some(start) = start {
                self.timing.decode += start.elapsed().as_nanos();
            }
            bytes += value.len();
            Ok(())
        })?;
        flush(&mut records)?;
        if let Some(start) = started {
            self.timing.records += start.elapsed().as_nanos();
        }
        if done {
            self.records = None;
        }
        Ok(done)
    }
}

impl ArchiveRecordVerification for Verification {
    fn advance(
        &mut self,
        cancel: &AtomicBool,
        until: Option<Instant>,
        published: &mut dyn FnMut(&[&EvidenceRef]) -> Result<Vec<bool>>,
        subjects: &mut ArchiveSubjectLookup<'_>,
    ) -> Result<Option<VerifiedArchive>> {
        check_cancel(cancel)?;
        if self.store.database().meta_mutation_epoch() != self.epoch {
            return Err(Error::ArchiveHistoryChanged);
        }
        if !self.advance_records(cancel, until, published, subjects)? {
            return Ok(None);
        }
        let started = Instant::now();
        let done = self
            .indexes
            .advance(&self.snapshot, &self.seal, until, &|| check_cancel(cancel))?;
        self.timing.indexes += started.elapsed().as_nanos();
        if !done {
            return Ok(None);
        }
        check_cancel(cancel)?;
        if self.store.database().meta_mutation_epoch() != self.epoch {
            return Err(Error::ArchiveHistoryChanged);
        }
        let started = Instant::now();
        let processing = self
            .writer
            .take()
            .map(|writer| writer.finish(self.seal.count))
            .transpose()?
            .map(|records| Box::new(records) as Box<dyn VerifiedArchiveRecords>);
        self.verified.record(self.epoch, &self.seal.storage_key);
        let timing = &self.timing;
        tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveVerifyDetail",
            facts=self.seal.count, decode_ns=timing.decode as u64,
            record_scan_and_proof_ns=timing.records.saturating_sub(timing.decode + timing.prepare) as u64,
            prepare_ns=timing.prepare as u64, index_scan_ns=timing.indexes as u64,
            inspected=timing.inspected, inspection_ns=timing.inspect as u64,
            finish_ns=started.elapsed().as_nanos() as u64,
            "verified native archive and prepared registration inputs");
        Ok(Some(VerifiedArchive {
            proof: Box::new(CommitProof {
                store: Arc::clone(&self.store),
                epoch: self.epoch,
            }),
            processing,
        }))
    }
}
