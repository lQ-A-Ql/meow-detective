use persistence_sqlite::repositories::{
    EvidenceLineageRepo, LineageRepoError, ProjectionClaim, ProjectionProgress, ProjectionState,
};
use persistence_sqlite::{CaseWriteSession, CaseWriteTx};

use super::super::{
    pages::LineageManifest, recovery::RecoveredLineage, LineagePublicationError,
    LineagePublicationResult,
};
use super::{now_ms, ProjectionLease};

pub(super) fn claim_for_page(
    connection: &mut CaseWriteSession,
    recovered: &mut RecoveredLineage,
    lease: &ProjectionLease<'_>,
) -> LineagePublicationResult<ProjectionClaim> {
    if recovered.claim.is_none() {
        claim(connection, recovered, lease)?;
    }
    recovered
        .claim
        .clone()
        .ok_or(LineagePublicationError::Binding)
}

/// A scheduler turn may wait longer than the lease. Reacquire only the expired
/// attempt at the exact durable checkpoint, inside the same write transaction.
pub(super) fn with_authority<T>(
    tx: &CaseWriteTx<'_>,
    manifest: &LineageManifest,
    lease: &ProjectionLease<'_>,
    claim: &mut ProjectionClaim,
    completed_pages: u64,
    next: Option<&super::super::pages::LineagePageCursor>,
    mut open: impl FnMut(&ProjectionClaim, u64) -> Result<T, LineageRepoError>,
) -> LineagePublicationResult<T> {
    let now = now_ms()?;
    let repo = EvidenceLineageRepo::new(tx);
    let expected = ProjectionProgress {
        completed_items: completed_pages,
        cursor: if completed_pages == 0 {
            None
        } else {
            next.map(serde_json::to_string).transpose()?
        },
    };
    match open(claim, now) {
        Ok(authority) => {
            repo.renew_projection_lease_if_due_in_transaction(
                tx,
                claim,
                &expected,
                now,
                lease.duration_ms,
            )?;
            return Ok(authority);
        }
        Err(LineageRepoError::LostProjectionOwner) => {}
        Err(error) => return Err(error.into()),
    }
    let checkpoint = lease.checkpoint;
    let intent = repo
        .projection_intent(&checkpoint.case_id, &checkpoint.intent_id)?
        .ok_or(LineageRepoError::LostProjectionOwner)?;
    if intent.state != ProjectionState::Running
        || intent.claim.as_ref() != Some(claim)
        || claim.owner_id != lease.owner
        || intent.assertion_version_id != checkpoint.assertion_version_id
        || intent.progress != expected
        || !repo.recover_expired_projection_for_run_in_transaction(
            tx,
            &manifest.binding.owner.key,
            &checkpoint.intent_id,
            &intent.projection,
            now,
        )?
    {
        tracing::warn!(target: "meow_import_postprocess", intent_id = %checkpoint.intent_id, attempt = claim.attempt_number,
            completed_pages, lease_until_ms = ?intent.lease_until_ms, now_ms = now,
            "lineage projection owner could not be resumed");
        return Err(LineageRepoError::LostProjectionOwner.into());
    }
    let renewed = repo.claim_projection_in_transaction(
        tx,
        &checkpoint.case_id,
        &checkpoint.intent_id,
        lease.owner,
        now,
        lease.duration_ms,
    )?;
    let authority = open(&renewed, now)?;
    tracing::trace!(target: "meow_import_postprocess", intent_id = %checkpoint.intent_id,
        previous_attempt = claim.attempt_number, attempt = renewed.attempt_number,
        completed_pages, "expired lineage projection reclaimed inside publication transaction");
    *claim = renewed;
    Ok(authority)
}

pub(super) fn claim(
    connection: &mut CaseWriteSession,
    recovered: &mut RecoveredLineage,
    lease: &ProjectionLease<'_>,
) -> LineagePublicationResult<bool> {
    let checkpoint = lease.checkpoint;
    let claim = connection.with_immediate_tx(|tx| {
        let repository = EvidenceLineageRepo::new(&tx);
        let intent = repository
            .projection_intent(&checkpoint.case_id, &checkpoint.intent_id)?
            .ok_or(LineagePublicationError::Binding)?;
        let cursor = recovered
            .next
            .as_ref()
            .map(serde_json::to_string)
            .transpose()?;
        if intent.progress.completed_items != recovered.completed_pages
            || (recovered.completed_pages != 0 && intent.progress.cursor != cursor)
        {
            return Err(LineagePublicationError::Binding);
        }
        if intent.state == ProjectionState::Completed {
            if recovered.next.is_some()
                || recovered.completed_pages != recovered.pages.manifest.page_count
            {
                return Err(LineagePublicationError::Binding);
            }
            return Ok(None);
        }
        if intent.state == ProjectionState::Running
            && !repository.recover_expired_projection_for_run_in_transaction(
                tx,
                &recovered.pages.manifest.binding.owner.key,
                &checkpoint.intent_id,
                &intent.projection,
                now_ms()?,
            )?
        {
            return Err(
                persistence_sqlite::repositories::LineageRepoError::LostProjectionOwner.into(),
            );
        }
        let claim = repository.claim_projection_in_transaction(
            tx,
            &checkpoint.case_id,
            &checkpoint.intent_id,
            lease.owner,
            now_ms()?,
            lease.duration_ms,
        )?;
        Ok(Some(claim))
    })?;
    recovered.claim = claim;
    Ok(recovered.claim.is_some())
}
