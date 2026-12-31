use domain::{
    structure::{SourceCaptureRef, SourceRevisionContent, TargetFailure},
    DataSourceId, DataSourceKind,
};
use rusqlite::params;

use crate::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};

use super::{validate_owner, StructureIntakeError, StructureIntakeRepo, StructureIntakeState};

impl<M: crate::CaseAccessMode> StructureIntakeRepo<'_, M> {
    pub fn claim(
        &self,
        case_id: &str,
        ticket_id: &str,
        owner_id: &str,
    ) -> Result<bool, StructureIntakeError>
    where
        M: crate::CaseWriteMode,
    {
        validate_owner(owner_id)?;
        let updated = self
            .connection
            .execute(
                "UPDATE structure_intakes SET owner_id=?3
                 WHERE case_id=?1 AND ticket_id=?2 AND state='pending'
                   AND (owner_id IS NULL OR owner_id=?3)",
                params![case_id, ticket_id, owner_id],
            )
            .map_err(crate::DbError::from)?;
        Ok(updated == 1)
    }

    pub fn freeze(
        &self,
        case_id: &str,
        ticket_id: &str,
        owner_id: &str,
        capture: &SourceCaptureRef,
    ) -> Result<(), StructureIntakeError>
    where
        M: crate::CaseWriteMode,
    {
        self.complete_capture(case_id, ticket_id, owner_id, capture, false)
    }

    pub fn observe(
        &self,
        case_id: &str,
        ticket_id: &str,
        owner_id: &str,
        capture: &SourceCaptureRef,
    ) -> Result<(), StructureIntakeError>
    where
        M: crate::CaseWriteMode,
    {
        self.complete_capture(case_id, ticket_id, owner_id, capture, true)
    }

    fn complete_capture(
        &self,
        case_id: &str,
        ticket_id: &str,
        owner_id: &str,
        capture: &SourceCaptureRef,
        observed: bool,
    ) -> Result<(), StructureIntakeError>
    where
        M: crate::CaseWriteMode,
    {
        validate_owner(owner_id)?;
        let transaction = self
            .connection
            .is_autocommit()
            .then(|| {
                rusqlite::Transaction::new_unchecked(
                    self.connection,
                    rusqlite::TransactionBehavior::Immediate,
                )
            })
            .transpose()
            .map_err(crate::DbError::from)?;
        let mut record = self
            .find(case_id, ticket_id)?
            .ok_or(StructureIntakeError::NotFound)?;
        if record.owner_id.as_deref() != Some(owner_id) {
            return Err(StructureIntakeError::LostOwner);
        }
        capture
            .validate()
            .map_err(|_| StructureIntakeError::SourceMismatch)?;
        if capture.source.case_id != record.input.case_id
            || capture.source.source_id != record.input.source_id
            || capture.acquisition_id != record.input.acquisition_id
        {
            return Err(StructureIntakeError::SourceMismatch);
        }
        let revisions = SourceRevisionRepo::<M>::from_conn(self.connection);
        revisions.require_current(&capture.source)?;
        let (_, content) = revisions.current(&capture.source.case_id, &capture.source.source_id)?;
        if content.acquisition_id != capture.acquisition_id {
            return Err(StructureIntakeError::SourceMismatch);
        }
        if observed {
            self.require_observed_content(capture, &content)?;
        }
        let (state, state_name) = if observed {
            (StructureIntakeState::Observed, "observed")
        } else {
            (StructureIntakeState::Frozen, "frozen")
        };
        if record.state != StructureIntakeState::Pending {
            if record.state == state && record.capture.as_ref() == Some(capture) {
                if let Some(transaction) = transaction {
                    transaction.commit().map_err(crate::DbError::from)?;
                }
                return Ok(());
            }
            return Err(StructureIntakeError::SourceMismatch);
        }
        record.capture = Some(capture.clone());
        record.state = state;
        record.validate()?;
        let capture_json = serde_json::to_string(capture)?;
        let updated = self
            .connection
            .execute(
                "UPDATE structure_intakes SET state=?5, capture_json=?4
                 WHERE case_id=?1 AND ticket_id=?2 AND owner_id=?3 AND state='pending'",
                params![case_id, ticket_id, owner_id, capture_json, state_name],
            )
            .map_err(crate::DbError::from)?;
        if updated != 1 {
            return Err(StructureIntakeError::LostOwner);
        }
        if let Some(transaction) = transaction {
            transaction.commit().map_err(crate::DbError::from)?;
        }
        Ok(())
    }

    fn require_observed_content(
        &self,
        capture: &SourceCaptureRef,
        content: &SourceRevisionContent,
    ) -> Result<(), StructureIntakeError> {
        let kind = DataSourceRepo::<M>::from_conn(self.connection)
            .source_kind(&DataSourceId(capture.source.source_id.clone()))?;
        if !matches!(
            kind,
            DataSourceKind::Raw
                | DataSourceKind::E01
                | DataSourceKind::LocalDisk
                | DataSourceKind::LogicalDirectory
                | DataSourceKind::LogicalArchive
                | DataSourceKind::AndroidSparse
                | DataSourceKind::NestedRange
        ) || *content
            != SourceRevisionContent::observed(
                capture.acquisition_id.clone(),
                content.logical_size,
                content.metadata_identity.clone(),
            )
        {
            return Err(StructureIntakeError::SourceMismatch);
        }
        Ok(())
    }

    pub fn fail(
        &self,
        case_id: &str,
        ticket_id: &str,
        owner_id: &str,
        failure: &TargetFailure,
    ) -> Result<(), StructureIntakeError>
    where
        M: crate::CaseWriteMode,
    {
        validate_owner(owner_id)?;
        failure
            .validate()
            .map_err(|_| StructureIntakeError::InvalidAuthorization)?;
        let updated = self
            .connection
            .execute(
                "UPDATE structure_intakes SET state='failed', failure_json=?4
                 WHERE case_id=?1 AND ticket_id=?2 AND owner_id=?3 AND state='pending'",
                params![
                    case_id,
                    ticket_id,
                    owner_id,
                    serde_json::to_string(failure)?
                ],
            )
            .map_err(crate::DbError::from)?;
        if updated != 1 {
            let stored = self
                .find(case_id, ticket_id)?
                .ok_or(StructureIntakeError::NotFound)?;
            if stored.state != StructureIntakeState::Failed
                || stored.owner_id.as_deref() != Some(owner_id)
                || stored.failure.as_ref() != Some(failure)
            {
                return Err(StructureIntakeError::LostOwner);
            }
        }
        Ok(())
    }
}
