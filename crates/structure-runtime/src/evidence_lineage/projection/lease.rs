use super::{
    now_ms, CaseWriteSession, EvidenceLineageRepo, LineageCheckpoint, LineagePublicationError,
    LineagePublicationResult, ProjectionState, RecoveredLineage, LEASE_MS,
};

pub(super) fn claim(
    connection: &mut CaseWriteSession,
    recovered: &mut RecoveredLineage,
    checkpoint: &LineageCheckpoint,
    owner: &str,
) -> LineagePublicationResult<bool> {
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
            owner,
            now_ms()?,
            LEASE_MS,
        )?;
        Ok(Some(claim))
    })?;
    recovered.claim = claim;
    Ok(recovered.claim.is_some())
}
