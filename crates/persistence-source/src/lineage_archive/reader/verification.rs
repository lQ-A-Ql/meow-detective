use std::{
    rc::Rc,
    sync::{atomic::AtomicBool, Arc},
    time::Instant,
};

use persistence_fjall::{SourceReadSnapshot, SourceStore};
use persistence_sqlite::repositories::{
    ArchiveCommitProof, ArchiveRecordVerification, ArchiveSeal, VerifiedArchive,
};

use super::super::{
    check_cancel,
    scan::{IndexVerification, RecordScan},
};
use super::{
    registration, validate_seal, verified_cache::VerifiedIndexCache, Error, Reader, Result,
};

pub(in crate::lineage_archive) mod demand;
pub(in crate::lineage_archive::reader) mod demand_outputs;
mod demand_outputs_codec;
mod demand_spill;
pub(super) mod processing;
mod processing_body;
mod processing_emit;
mod processing_merge;
mod processing_start;
pub(in crate::lineage_archive::reader) mod record_decode;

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

pub(super) struct NamespaceVerification {
    seal: ArchiveSeal,
    store: Arc<SourceStore>,
    snapshot: SourceReadSnapshot,
    epoch: u64,
    records: Option<RecordScan>,
    indexes: Option<IndexVerification>,
    receipt_bound: bool,
    verified: Rc<VerifiedIndexCache>,
    records_ns: u128,
    indexes_ns: u128,
}

impl NamespaceVerification {
    pub(super) fn start(reader: &Reader, seal: &ArchiveSeal) -> Result<Self> {
        if seal.kind != "namespace" {
            return Err(Error::Binding("archive kind"));
        }
        let (epoch, snapshot) = reader.store.database().read_meta_snapshot();
        validate_seal(&snapshot, seal)?;
        let (receipt_bound, _) = reader.verified_indexes.take_written_handoff(epoch, seal);
        Ok(Self {
            seal: seal.clone(),
            store: Arc::clone(&reader.store),
            snapshot,
            epoch,
            records: Some(RecordScan::default()),
            indexes: (!reader.verified_indexes.contains(epoch, seal))
                .then(IndexVerification::default),
            receipt_bound,
            verified: Rc::clone(&reader.verified_indexes),
            records_ns: 0,
            indexes_ns: 0,
        })
    }

    fn advance_records(&mut self, cancel: &AtomicBool, until: Option<Instant>) -> Result<bool> {
        let Some(scan) = &mut self.records else {
            return Ok(true);
        };
        let started = Instant::now();
        let done = scan.advance(&self.snapshot, &self.seal, until, |_, value| {
            check_cancel(cancel)?;
            // The writer checked every typed receipt before encoding. RecordScan
            // still proves the exact bytes, order, count and root on readback.
            if self.receipt_bound {
                return Ok(());
            }
            registration::verify_namespace_receipt(&self.seal, value)
        })?;
        self.records_ns += started.elapsed().as_nanos();
        if done {
            self.records = None;
        }
        Ok(done)
    }
}

impl ArchiveRecordVerification for NamespaceVerification {
    fn advance(
        &mut self,
        cancel: &AtomicBool,
        until: Option<Instant>,
    ) -> Result<Option<VerifiedArchive>> {
        check_cancel(cancel)?;
        if self.store.database().meta_mutation_epoch() != self.epoch {
            return Err(Error::ArchiveHistoryChanged);
        }
        if !self.advance_records(cancel, until)? {
            return Ok(None);
        }
        if let Some(indexes) = &mut self.indexes {
            let started = Instant::now();
            let done =
                indexes.advance(&self.snapshot, &self.seal, until, &|| check_cancel(cancel))?;
            self.indexes_ns += started.elapsed().as_nanos();
            if !done {
                return Ok(None);
            }
        }
        check_cancel(cancel)?;
        if self.store.database().meta_mutation_epoch() != self.epoch {
            return Err(Error::ArchiveHistoryChanged);
        }
        self.verified.record(self.epoch, &self.seal, None);
        tracing::trace!(target: "meow_import_postprocess", stage = "lineageArchiveVerifyDetail",
            kind=%self.seal.kind, reused_indexes=self.indexes.is_none(), receipt_bound=self.receipt_bound,
            facts=self.seal.count, record_scan_and_proof_ns=self.records_ns as u64,
            index_scan_ns=self.indexes_ns as u64,
            "verified native namespace archive");
        Ok(Some(VerifiedArchive {
            proof: Box::new(CommitProof {
                store: Arc::clone(&self.store),
                epoch: self.epoch,
            }),
            processing: None,
        }))
    }
}
