use super::{
    EvidenceLineageRepo, LineageRepoError as Error, LineageRepoResult as Result, ReceiptRef,
};
use domain::evidence_lineage::{EvidenceKind, EvidenceRef};
use std::collections::BTreeMap;

/// Obtained from a complete archive scan before entering the report write transaction.
/// Each entry binds the artifact's original bytes and its exact file parent.
pub struct ReportArchiveProof {
    receipt: ReceiptRef,
    intent: String,
    root: String,
    records: BTreeMap<String, (String, Option<String>)>,
}

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub fn report_archive_proof(
        &self,
        receipt: &ReceiptRef,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> Result<Option<ReportArchiveProof>> {
        let source = receipt.generation().source_revision();
        let mut registrations = self
            .archives(&source.case_id, i64::MAX as u64)?
            .into_iter()
            .filter(|reg| {
                reg.seal.kind == "native-processing"
                    && reg.seal.receipt_id == receipt.id()
                    && reg.seal.source_id == source.source_id
                    && reg.seal.revision == source.revision
            });
        let Some(reg) = registrations.next() else {
            return Ok(None);
        };
        if registrations.next().is_some() {
            return Err(Error::Conflict("multiple archived analysis results"));
        }
        let mut records = BTreeMap::new();
        self.reader()?.verify_records(&reg, &mut |record| {
            if cancel.load(std::sync::atomic::Ordering::Acquire) {
                return Err(Error::Database(crate::DbError::ReadCancelled));
            }
            if record.execution.verification().receipt() != receipt {
                return Err(Error::Binding("archived analysis receipt"));
            }
            let definition = record.version.definition();
            if definition.subject.kind() != EvidenceKind::Artifact {
                return Ok(());
            }
            let id = definition
                .subject
                .local_id()
                .ok_or(Error::Binding("archived artifact id"))?;
            let digest = definition.payload["recordSha256"]
                .as_str()
                .ok_or(Error::Binding("archived artifact digest"))?;
            let parent = definition
                .fixed_inputs
                .iter()
                .find(|input| input.kind() == EvidenceKind::File)
                .and_then(EvidenceRef::local_id)
                .map(str::to_owned);
            if records
                .insert(id.to_owned(), (digest.into(), parent))
                .is_some()
            {
                return Err(Error::Conflict("duplicate archived artifact"));
            }
            Ok(())
        })?;
        Ok(Some(ReportArchiveProof {
            receipt: receipt.clone(),
            intent: reg.intent,
            root: reg.seal.root,
            records,
        }))
    }
}

impl ReportArchiveProof {
    pub(super) fn require_registration<M: crate::CaseAccessMode>(
        &self,
        repo: &EvidenceLineageRepo<'_, M>,
        receipt: &ReceiptRef,
    ) -> Result<()> {
        if &self.receipt != receipt
            || !repo
                .archives(receipt.generation().case_id(), i64::MAX as u64)?
                .iter()
                .any(|r| {
                    r.intent == self.intent
                        && r.seal.root == self.root
                        && r.seal.receipt_id == receipt.id()
                })
        {
            return Err(Error::Binding("report archive changed"));
        }
        Ok(())
    }

    pub(super) fn require_record(
        &self,
        record: &domain::report::ReportArtifactWitness,
    ) -> Result<()> {
        let Some((digest, file)) = self.records.get(&record.artifact_id) else {
            return Err(Error::Binding("report artifact archive membership"));
        };
        if *digest != record.record_sha256 || *file != record.source_object_id {
            return Err(Error::Binding("report artifact archive contents"));
        }
        Ok(())
    }
}
