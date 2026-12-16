use super::{EvidenceLineageRepo, LineageRepoError, LineageRepoResult};
use crate::repositories::storage_object_repo::StorageObjectRepo;
use domain::{
    evidence_lineage::{AvailabilityCheck, EvidenceRef, UnavailableReason},
    structure::SourceRevisionRef,
};
use rusqlite::{params, OptionalExtension};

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
        let current: Option<(String, String)> = self
            .conn
            .query_row(
                "SELECT source.case_id,revision.content_json FROM data_sources AS source
             JOIN source_revisions AS revision ON revision.source_id=source.id
             WHERE source.id=?1 ORDER BY revision.revision DESC LIMIT 1",
                [&version.derived_source_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()?;
        let Some((case_id, json)) = current else {
            return Ok((
                Some(UnavailableReason::SourceDeleted),
                version.parent_source_revisions,
            ));
        };
        if case_id != reference.case_id() {
            return Ok((
                Some(UnavailableReason::VersionConflict),
                version.parent_source_revisions,
            ));
        }
        let content: domain::structure::SourceRevisionContent = super::storage::decode(&json)?;
        let conflicted: bool = self.conn.query_row(
            "SELECT EXISTS(SELECT 1 FROM storage_objects WHERE id=?1 AND case_id=?2 AND identity_state='conflicted')",
            params![version.storage_object_id, case_id], |row| row.get(0),
        )?;
        let reason = if conflicted {
            Some(UnavailableReason::VersionConflict)
        } else {
            evaluator(AvailabilityCheck::ObjectVersion(&version, &content))
        };
        Ok((reason, version.parent_source_revisions))
    }
}
