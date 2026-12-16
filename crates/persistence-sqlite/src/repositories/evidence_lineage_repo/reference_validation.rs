use domain::evidence_lineage::{EvidenceRef, GenerationRef};
use domain::structure::SourceRevisionRef;
use rusqlite::{params, Connection, OptionalExtension};

use crate::repositories::{
    source_revision_repo::SourceRevisionRepo, storage_object_repo::StorageObjectRepo,
};

use super::{storage, EvidenceLineageRepo, LineageRepoError, LineageRepoResult};

pub(super) fn require_current(
    conn: &Connection,
    source: &SourceRevisionRef,
) -> LineageRepoResult<()> {
    SourceRevisionRepo::<crate::ReadOnly>::from_conn(conn)
        .require_current(source)
        .map_err(|error| match error {
            crate::DbError::SourceRevisionChanged => LineageRepoError::StaleRevision,
            error => LineageRepoError::Database(error),
        })
}

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub(super) fn require_reference(&self, reference: &EvidenceRef) -> LineageRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.require_reference_with_generation(reference, None)
    }

    pub(super) fn require_reference_with_generation(
        &self,
        reference: &EvidenceRef,
        verified: Option<&GenerationRef>,
    ) -> LineageRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        storage::require_case(self.conn, reference.case_id())?;
        if let Some(receipt) = reference.receipt_ref() {
            if !self.store_receipt(receipt)? {
                super::receipt_validation::resolve(self.conn, receipt)?;
            }
        } else if let Some(generation) = reference.generation() {
            if verified != Some(generation) {
                self.require_generation(generation)?;
            }
        } else if let Some(source) = reference.source() {
            require_current(self.conn, source)?;
        }
        if let Some(id) = reference.observation_id() {
            let source = reference
                .source()
                .ok_or(LineageRepoError::Binding("observation source"))?;
            let valid: bool = self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM structure_observations
                 WHERE id=?1 AND case_id=?2 AND source_id=?3 AND source_revision=?4
                    AND state='published')",
                params![id.0, source.case_id, source.source_id, source.revision],
                |row| row.get(0),
            )?;
            if !valid {
                return Err(LineageRepoError::Binding("published observation"));
            }
        }
        if let Some(id) = reference.object_version_id() {
            self.require_object_version(reference.case_id(), &id.0)?;
        }
        if let Some(identity) = reference.assertion_identity() {
            let stored = self
                .version(identity.case_id(), identity.version_id())?
                .ok_or(LineageRepoError::NotFound("assertion reference"))?;
            if stored.version.identity() != identity {
                return Err(LineageRepoError::Binding("assertion logical key"));
            }
            let available = self.availability_using(reference, &stored.version)?;
            if !available.is_available() {
                if available.gaps().iter().any(|gap| {
                    gap.reason() == domain::evidence_lineage::UnavailableReason::RevisionChanged
                }) {
                    return Err(LineageRepoError::StaleRevision);
                }
                return Err(LineageRepoError::Binding("assertion input is unavailable"));
            }
        }
        Ok(())
    }

    pub(super) fn require_generation(&self, generation: &GenerationRef) -> LineageRepoResult<()> {
        let receipt = self.generation_receipt(generation)?;
        super::receipt_validation::resolve(self.conn, &receipt)
    }

    pub(super) fn generation_receipt(
        &self,
        generation: &GenerationRef,
    ) -> LineageRepoResult<domain::evidence_lineage::ReceiptRef> {
        let source = generation.source_revision();
        let reference:Option<String>=self.conn.query_row(
            "SELECT binding.reference_json FROM lineage_generation_receipts AS binding
             WHERE binding.case_id=?1 AND binding.source_id=?2 AND binding.source_revision=?3
                AND binding.generation=?4 AND (
                    (binding.receipt_kind IN ('read_verification','snapshot_analysis') AND EXISTS(
                        SELECT 1 FROM structure_receipt_bodies WHERE case_id=binding.case_id
                            AND receipt_id=binding.receipt_id AND source_id=binding.source_id
                            AND source_revision=binding.source_revision
                    )) OR (binding.receipt_kind='observation_publication' AND EXISTS(
                        SELECT 1 FROM structure_observations WHERE case_id=binding.case_id
                            AND source_id=binding.source_id AND source_revision=binding.source_revision
                            AND generation=binding.generation AND receipt=binding.receipt_id AND state='published'
                    )) OR (binding.receipt_kind='source_publication' AND EXISTS(
                        SELECT 1 FROM data_source_catalog_publications WHERE data_source_id=binding.source_id
                            AND catalog_digest=binding.receipt_id AND state='published'
                    ))
                ) ORDER BY binding.receipt_key LIMIT 1",
            params![
                source.case_id,
                source.source_id,
                source.revision,
                generation.generation()
            ],
            |row| row.get(0),
        ).optional()?;
        let reference = reference.ok_or(LineageRepoError::Binding("unadmitted generation"))?;
        storage::decode(&reference)
    }

    fn require_object_version(&self, case_id: &str, version_id: &str) -> LineageRepoResult<()> {
        let version = StorageObjectRepo::<M>::from_conn(self.conn)
            .version_by_id(case_id, version_id)?
            .ok_or(LineageRepoError::NotFound("storage object version"))?;
        for source_id in [&version.owner_source_id, &version.derived_source_id] {
            let same_case: bool = self.conn.query_row(
                "SELECT EXISTS(SELECT 1 FROM data_sources WHERE id=?1 AND case_id=?2)",
                params![source_id, case_id],
                |row| row.get(0),
            )?;
            if !same_case {
                return Err(LineageRepoError::Binding("storage object source case"));
            }
        }
        for parent in &version.parent_source_revisions {
            if parent.case_id != case_id {
                return Err(LineageRepoError::Binding("storage object parent case"));
            }
            require_current(self.conn, parent)?;
        }
        Ok(())
    }
}
