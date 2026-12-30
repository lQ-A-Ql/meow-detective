use super::{EvidenceLineageRepo, LineageRepoError, LineageRepoResult};
use crate::repositories::storage_object_repo::StorageObjectRepo;
use domain::{
    evidence_lineage::{AvailabilityCheck, EvidenceRef, UnavailableReason},
    structure::SourceRevisionRef,
};
use rusqlite::params;

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub(super) fn object_availability(
        &self,
        reference: &EvidenceRef,
        evaluator: &impl Fn(AvailabilityCheck<'_>) -> Option<UnavailableReason>,
    ) -> LineageRepoResult<(Option<UnavailableReason>, Vec<SourceRevisionRef>)> {
        let id = reference
            .object_version_id()
            .ok_or(LineageRepoError::Invalid("object reference"))?;
        let Some(version) = StorageObjectRepo::<M>::from_conn(self.conn)
            .version_by_id(reference.case_id(), &id.0)?
        else {
            return Ok((Some(UnavailableReason::VersionConflict), vec![]));
        };
        if version.validate().is_err()
            || version.consistency == domain::structure::RevisionConsistency::Conflicted
        {
            return Ok((
                Some(UnavailableReason::VersionConflict),
                version.parent_source_revisions,
            ));
        }
        let conflicted: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM storage_objects WHERE id=?1 AND case_id=?2 AND identity_state='conflicted')",
            params![version.storage_object_id, reference.case_id()], |row| row.get(0),
        )?;
        if conflicted {
            return Ok((
                Some(UnavailableReason::VersionConflict),
                version.parent_source_revisions,
            ));
        }
        let mut statement = self.conn.prepare_cached(
            "SELECT r.content_json FROM storage_version_publications p
             JOIN source_revisions r ON r.source_id=p.source_id
             WHERE p.version_id=?1 AND r.case_id=?2
             AND r.revision=(SELECT MAX(revision) FROM source_revisions WHERE source_id=p.source_id)
             ORDER BY p.sequence DESC",
        )?;
        let mut rows = statement.query(params![version.id.0, reference.case_id()])?;
        let mut reason = Some(UnavailableReason::SourceDeleted);
        while let Some(row) = rows.next()? {
            let content = super::storage::decode(&row.get::<_, String>(0)?)?;
            reason = evaluator(AvailabilityCheck::ObjectVersion(&version, &content));
            if reason.is_none() {
                break;
            }
        }
        Ok((reason, version.parent_source_revisions))
    }
}
