use domain::evidence_lineage::{EvidenceKind, EvidenceRef};
use domain::structure::SourceRevisionRef;
use rusqlite::{params, OptionalExtension};

use super::{storage, EvidenceLineageRepo, LineageRepoError, LineageRepoResult};

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub fn reference(
        &self,
        case_id: &str,
        reference_id: &str,
    ) -> LineageRepoResult<Option<EvidenceRef>> {
        self.reference_with_source(case_id, reference_id, None, false)
    }

    pub(super) fn bound_reference(
        &self,
        reference: &EvidenceRef,
        id: &str,
    ) -> LineageRepoResult<Option<EvidenceRef>> {
        self.bound_reference_with_archive_filter(reference, id, false)
    }

    pub(super) fn bound_reference_with_archive_filter(
        &self,
        reference: &EvidenceRef,
        id: &str,
        archive_absent: bool,
    ) -> LineageRepoResult<Option<EvidenceRef>> {
        // Archive records can refer to a case-wide object version, but their
        // file, artifact and timeline references always belong to their source.
        let source = match reference.kind() {
            EvidenceKind::File | EvidenceKind::Artifact | EvidenceKind::Timeline => {
                reference.source()
            }
            _ => None,
        };
        self.reference_with_source(reference.case_id(), id, source, archive_absent)
    }

    fn reference_with_source(
        &self,
        case_id: &str,
        reference_id: &str,
        source: Option<&SourceRevisionRef>,
        archive_absent: bool,
    ) -> LineageRepoResult<Option<EvidenceRef>> {
        storage::text(case_id)?;
        storage::text(reference_id)?;
        let row = self.reference_json(case_id, reference_id)?;
        if row.is_none() {
            return if archive_absent {
                Ok(None)
            } else {
                self.archive_reference(case_id, reference_id, source)
            };
        }
        row.map(|json| {
            let reference: EvidenceRef = storage::decode(&json)?;
            if reference.case_id() != case_id || reference.canonical_id()? != reference_id {
                return Err(LineageRepoError::Conflict("reference identity"));
            }
            Ok(reference)
        })
        .transpose()
    }

    pub(super) fn store_reference_body(&self, reference: &EvidenceRef) -> LineageRepoResult<String>
    where
        M: crate::CaseWriteMode,
    {
        let id = reference.canonical_id()?;
        let json = storage::encode(reference)?;
        self.store_encoded_reference(reference, &id, &json)?;
        Ok(id)
    }

    pub(super) fn store_encoded_reference(
        &self,
        reference: &EvidenceRef,
        id: &str,
        json: &str,
    ) -> LineageRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        if let Some(prior) = self.reference_json(reference.case_id(), id)? {
            if prior != json {
                return Err(LineageRepoError::Conflict("reference body"));
            }
            return Ok(());
        }
        self.conn.prepare_cached(
            "INSERT INTO lineage_evidence_refs(case_id,ref_id,kind,reference_json) VALUES(?1,?2,?3,?4)",
        )?.execute(
            params![reference.case_id(), id, storage::tag(&reference.kind())?, json],
        )?;
        Ok(())
    }

    pub(super) fn reference_json(
        &self,
        case_id: &str,
        reference_id: &str,
    ) -> LineageRepoResult<Option<String>> {
        Ok(self
            .conn
            .prepare_cached(
                "SELECT reference_json FROM lineage_evidence_refs WHERE case_id=?1 AND ref_id=?2",
            )?
            .query_row(params![case_id, reference_id], |row| row.get(0))
            .optional()?)
    }
}
