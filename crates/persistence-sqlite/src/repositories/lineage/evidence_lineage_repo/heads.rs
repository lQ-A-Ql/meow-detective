use domain::evidence_lineage::AssertionIdentity;
use rusqlite::{params, OptionalExtension, Transaction};

use super::{
    audit, storage, AssertionHeadChange, EvidenceLineageRepo, HeadExpectation, LineageRepoError,
    LineageRepoResult,
};

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub fn head(
        &self,
        case_id: &str,
        logical_key: &str,
    ) -> LineageRepoResult<Option<AssertionHeadChange>> {
        let row = self.row_head(case_id, logical_key)?;
        let archived = self.archive_head(case_id, logical_key)?;
        Ok(row
            .into_iter()
            .chain(archived)
            .max_by_key(|h| h.ledger_sequence))
    }

    pub(super) fn row_head(
        &self,
        case_id: &str,
        logical_key: &str,
    ) -> LineageRepoResult<Option<AssertionHeadChange>> {
        storage::text(case_id)?;
        storage::text(logical_key)?;
        let row: Option<(String, Option<String>, u64)> = self
            .conn
            .prepare_cached(
                "SELECT head.version_id,history.previous_version_id,head.ledger_sequence
             FROM provenance_assertion_heads AS head
             JOIN provenance_assertion_head_history AS history
                ON history.case_id=head.case_id AND history.ledger_sequence=head.ledger_sequence
             WHERE head.case_id=?1 AND head.logical_key=?2",
            )?
            .query_row(params![case_id, logical_key], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })
            .optional()?;
        row.map(|(version, previous, ledger_sequence)| {
            Ok(AssertionHeadChange {
                identity: AssertionIdentity::new(case_id, logical_key, version)?,
                previous: previous
                    .map(|version| AssertionIdentity::new(case_id, logical_key, version))
                    .transpose()?,
                ledger_sequence,
            })
        })
        .transpose()
    }

    pub(super) fn check_head(
        &self,
        identity: &AssertionIdentity,
        expected: HeadExpectation<'_>,
    ) -> LineageRepoResult<Option<AssertionHeadChange>> {
        let current = self.row_head(identity.case_id(), identity.logical_key())?;
        Self::validate_head(identity, expected, current.as_ref())?;
        Ok(current)
    }

    pub(super) fn validate_head(
        identity: &AssertionIdentity,
        expected: HeadExpectation<'_>,
        current: Option<&AssertionHeadChange>,
    ) -> LineageRepoResult<()> {
        if let HeadExpectation::Version(prior) = expected {
            prior.validate()?;
            if prior.case_id() != identity.case_id()
                || prior.logical_key() != identity.logical_key()
            {
                return Err(LineageRepoError::Binding("expected assertion head"));
            }
        }
        if current.is_some_and(|head| head.identity == *identity) {
            return Ok(());
        }
        let valid = match expected {
            HeadExpectation::Preserve => true,
            HeadExpectation::Absent => current.is_none(),
            HeadExpectation::Version(prior) => current.is_some_and(|head| head.identity == *prior),
        };
        if !valid {
            return Err(LineageRepoError::HeadConflict);
        }
        Ok(())
    }

    pub(super) fn advance_head(
        &self,
        tx: &Transaction<'_>,
        identity: &AssertionIdentity,
        expected: HeadExpectation<'_>,
        actor_id: &str,
        newly_validated: bool,
        prior: Option<&AssertionHeadChange>,
    ) -> LineageRepoResult<bool>
    where
        M: crate::CaseWriteMode,
    {
        if matches!(expected, HeadExpectation::Preserve) {
            return Ok(false);
        }
        if prior.is_some_and(|head| head.identity == *identity) {
            return Ok(false);
        }
        if !newly_validated {
            let record = self
                .version(identity.case_id(), identity.version_id())?
                .ok_or(LineageRepoError::NotFound("assertion head version"))?;
            self.require_reference(&record.version.definition().subject)?;
            for input in &record.version.definition().fixed_inputs {
                self.require_reference(input)?;
            }
        }
        let previous = prior.map(|head| head.identity.version_id());
        let sequence = audit::append(
            tx,
            identity.case_id(),
            actor_id,
            crate::repositories::audit_repo::AuditAction::LineageAssertionHead,
            identity.version_id(),
            &serde_json::json!({
                "versionId": identity.version_id(), "previousVersionId": previous,
            }),
        )?;
        self.conn
            .prepare_cached(
                "INSERT INTO provenance_assertion_head_history(
                case_id,logical_key,version_id,previous_version_id,ledger_sequence
             ) VALUES(?1,?2,?3,?4,?5)",
            )?
            .execute(params![
                identity.case_id(),
                identity.logical_key(),
                identity.version_id(),
                previous,
                sequence
            ])?;
        let changed = match previous {
            None => self.conn.prepare_cached(
                "INSERT INTO provenance_assertion_heads(case_id,logical_key,version_id,ledger_sequence)
                 VALUES(?1,?2,?3,?4)",
            )?.execute(
                params![identity.case_id(), identity.logical_key(), identity.version_id(), sequence],
            )?,
            Some(previous) => self.conn.prepare_cached(
                "UPDATE provenance_assertion_heads SET version_id=?3,ledger_sequence=?4
                 WHERE case_id=?1 AND logical_key=?2 AND version_id=?5",
            )?.execute(
                params![identity.case_id(), identity.logical_key(), identity.version_id(), sequence, previous],
            )?,
        };
        if changed != 1 {
            return Err(LineageRepoError::HeadConflict);
        }
        Ok(true)
    }
}
