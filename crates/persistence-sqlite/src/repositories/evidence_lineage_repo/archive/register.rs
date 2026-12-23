use super::super::{
    audit, reference_validation, storage, EvidenceLineageRepo, LineageRepoError, LineageRepoResult,
    ProjectionExecutionAuthority,
};
use super::{ArchiveSeal, Registration};
use crate::repositories::AuditAction;
use rusqlite::params;

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub fn archive_sequence(
        &self,
        case: &str,
        source: &str,
        revision: u64,
        kind: &str,
    ) -> LineageRepoResult<u64> {
        Ok(self.conn.query_row(
            "SELECT coalesce(max(ledger_sequence),0) FROM lineage_archives
             WHERE case_id=?1 AND source_id=?2 AND source_revision=?3 AND kind=?4",
            params![case, source, revision, kind],
            |row| row.get(0),
        )?)
    }

    pub fn register_archive(
        &self,
        tx: &crate::CaseWriteTx<'_>,
        authority: &mut ProjectionExecutionAuthority<'_, '_>,
        seal: &ArchiveSeal,
        cancel: &std::sync::atomic::AtomicBool,
    ) -> LineageRepoResult<u64>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction(tx.transaction())?;
        let claim = &authority.claim;
        let source = authority.receipt.source_revision();
        let intent = self
            .projection_intent(&claim.case_id, &claim.intent_id)?
            .ok_or(LineageRepoError::NotFound("archive intent"))?;
        let saved = self
            .version(&claim.case_id, &intent.assertion_version_id)?
            .ok_or(LineageRepoError::NotFound("archive manifest"))?;
        let manifest = &saved.version.definition().payload["manifest"];
        let valid_adapter = match seal.kind.as_str() {
            "namespace" => {
                manifest["origin"]["nativeKind"] == "namespace"
                    && authority.activity.work.operation_id == "traverse-native-namespace"
            }
            "native-processing" => {
                manifest["origin"]["analysisProfile"] == "native-processing"
                    && authority.activity.work.adapter_id == "native-processing"
            }
            _ => false,
        };
        if !valid_adapter
            || seal.manifest != authority.manifest_sha256
            || seal.receipt_id != authority.receipt.id()
            || seal.source_id != source.source_id
            || seal.revision != source.revision
            || seal.count == 0
            || seal.count.checked_add(1) != manifest["factCount"].as_u64()
            || intent.progress.completed_items != 0
            || intent.claim.as_ref() != Some(claim)
            || !std::ptr::eq(tx.transaction(), authority.transaction)
        {
            return Err(LineageRepoError::Binding("archive registration"));
        }
        storage::digest(&seal.root)?;
        storage::digest(&seal.index_digest)?;
        storage::digest(&seal.storage_key)?;
        reference_validation::require_current(self.conn, source)?;
        if self.archive_sequence(&claim.case_id, &seal.source_id, seal.revision, &seal.kind)?
            != seal.prior_sequence
        {
            return Err(LineageRepoError::HeadConflict);
        }
        if seal.kind == "native-processing"
            && authority.activity.work.operation_id == "process-timeline"
        {
            // Sealing runs outside SQLite. Recheck mutable evidence state against the same
            // SQLite write snapshot that makes the sealed archive visible.
            let registration = Registration {
                intent: claim.intent_id.clone(),
                sequence: seal.prior_sequence,
                seal: seal.clone(),
            };
            self.reader()?
                .verify_records(&registration, &mut |record| {
                    if cancel.load(std::sync::atomic::Ordering::Acquire) {
                        return Err(LineageRepoError::Database(crate::DbError::ReadCancelled));
                    }
                    let definition = record.version.definition();
                    if record.execution.verification().receipt() != authority.binding.receipt()
                        || definition.subject.kind()
                            != domain::evidence_lineage::EvidenceKind::Timeline
                        || definition.fixed_inputs.len() != 1
                    {
                        return Err(LineageRepoError::Binding("timeline archive evidence"));
                    }
                    let subject = &definition.subject;
                    authority.validation.require_receipt_inputs(self, subject)?;
                    if let Some(previous) =
                        self.reference(subject.case_id(), &subject.canonical_id()?)?
                    {
                        if &previous != subject {
                            return Err(LineageRepoError::Conflict("reference body"));
                        }
                        authority.validation.require_available(self, subject)?;
                    }
                    // A new subject is only visible after registration. Its membership was
                    // verified before sealing; its already-published parent must still be live.
                    let parent = &definition.fixed_inputs[0];
                    authority.validation.require_available(self, parent)?;
                    authority.validation.require_receipt_inputs(self, parent)?;
                    Ok(())
                })?;
        }
        let sequence = audit::append(
            tx.transaction(),
            &claim.case_id,
            "system",
            AuditAction::LineageArchivePublish,
            &claim.intent_id,
            seal,
        )?;
        self.conn.execute(
            "INSERT INTO lineage_archives
             (case_id,intent_id,source_id,source_revision,manifest_sha256,archive_sha256,fact_count,ledger_sequence,kind)
             VALUES(?1,?2,?3,?4,?5,?6,?7,?8,?9)",
            params![claim.case_id,claim.intent_id,seal.source_id,seal.revision,
                seal.manifest,seal.root,seal.count,sequence,seal.kind])?;
        authority.effects.reset = true;
        Ok(sequence)
    }

    pub fn archives(&self, case: &str, through: u64) -> LineageRepoResult<Vec<Registration>> {
        let mut result = Vec::new();
        let mut cursor = 0u64;
        loop {
            let page = self.archive_registration_page(case, cursor, 100)?;
            if page.is_empty() {
                break;
            }
            for entry in page {
                if entry.sequence > through {
                    return Ok(result);
                }
                cursor = entry.sequence;
                result.push(entry);
            }
        }
        Ok(result)
    }
}
