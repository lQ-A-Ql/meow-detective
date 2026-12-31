use std::{ops::Deref, path::Path, sync::atomic::AtomicBool};

use domain::structure::{
    ActivitySubject, StructureAttemptRef, StructureResourcePolicy, VerificationReceipt,
};
use persistence_source::analysis_results::SourcePageStorage;
use persistence_sqlite::repositories::SnapshotExecutionEvidence;

use super::{
    page_writer::{PageWriter, SealedPages},
    EncodedLineageFact, LineageBinding, LineageCheckpoint, LineageManifest, LineageOrigin,
    LineagePublicationResult, LineageVerification,
};

pub struct PreparedLineage {
    pub(super) pages: SealedPages,
    pub(super) snapshot: Option<SnapshotExecutionEvidence>,
}

impl PreparedLineage {
    pub fn checkpoint(&self) -> LineagePublicationResult<LineageCheckpoint> {
        self.pages.identity.checkpoint(super::manifest::PROJECTION)
    }

    pub fn manifest(&self) -> &LineageManifest {
        &self.pages.manifest
    }
}

pub struct LineagePreparation<'storage> {
    pub(super) native: &'storage SourcePageStorage,
    writer: PageWriter,
    pub snapshot: Option<SnapshotExecutionEvidence>,
    deadline_unix_ms: Option<u64>,
}

impl Deref for LineagePreparation<'_> {
    type Target = LineageBinding;

    fn deref(&self) -> &Self::Target {
        &self.writer.manifest.binding
    }
}

impl LineagePreparation<'_> {
    pub fn working_set_bytes(page_bytes: u64) -> Option<u64> {
        PageWriter::working_set_bytes(page_bytes)
    }

    pub fn build(
        root: &Path,
        binding: LineageBinding,
        origin: LineageOrigin,
        verification: LineageVerification,
        policy: &StructureResourcePolicy,
        cancel: &AtomicBool,
        populate: impl FnOnce(&mut LineagePreparation<'_>) -> LineagePublicationResult<()>,
    ) -> LineagePublicationResult<PreparedLineage> {
        let attempt = StructureAttemptRef {
            attempt_id: binding.owner.attempt_id.clone(),
            owner: binding.owner.owner_id.clone(),
        };
        let writer = PageWriter::new(binding, origin, verification, policy, cancel)?;
        let generation = writer.manifest.binding.receipt.generation();
        let native = SourcePageStorage::open(
            root,
            generation.source_revision(),
            writer.manifest.origin.scope(),
            &attempt,
        )?;
        let mut prepared = LineagePreparation {
            native: &native,
            writer,
            snapshot: None,
            deadline_unix_ms: policy.deadline_unix_ms,
        };
        populate(&mut prepared)?;
        let LineagePreparation {
            writer, snapshot, ..
        } = prepared;
        let pages = writer.finish(native)?;
        evidence_core::reader::check_read_control(cancel, policy.deadline_unix_ms)?;
        Ok(PreparedLineage { pages, snapshot })
    }

    pub fn range(
        &mut self,
        connection: &(impl persistence_sqlite::CaseReadAccess + ?Sized),
        subject: &ActivitySubject,
        receipt: &VerificationReceipt,
        cancel: &AtomicBool,
    ) -> LineagePublicationResult<()> {
        self.native.require_range_inputs(receipt)?;
        super::range::prepare(subject, receipt, self)?;
        super::range_trace::prepare(connection, subject, receipt, cancel, self)
    }

    pub fn require_snapshot_inputs(
        &self,
        receipt: &domain::structure::SnapshotAnalysisReceipt,
    ) -> LineagePublicationResult<()> {
        Ok(self.native.require_snapshot_inputs(receipt)?)
    }

    pub fn push_fact(&mut self, fact: EncodedLineageFact) -> LineagePublicationResult<()> {
        self.writer.push(self.native, fact)
    }

    pub fn page_rows(&self) -> usize {
        self.writer.manifest.page_rows as usize
    }

    pub fn page_bytes(&self) -> u64 {
        self.writer.manifest.page_bytes
    }

    pub fn deadline_unix_ms(&self) -> Option<u64> {
        self.deadline_unix_ms
    }
}
