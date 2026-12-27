use domain::{evidence_lineage::EvidenceRef, structure::RunOwner};
use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::LineageRepoError;
use persistence_sqlite::repositories::ProjectionIntent;
use persistence_sqlite::repositories::ProjectionState;
use persistence_sqlite::CaseWriteSession;

use super::{LineageManifest, LineagePublicationError, LineagePublicationResult};

pub(super) fn prepare(
    connection: &mut CaseWriteSession,
    owner: &RunOwner,
    intent: &ProjectionIntent,
    manifest: &LineageManifest,
    now: u64,
) -> LineagePublicationResult<bool> {
    if manifest.binding.owner.key != owner.key {
        return Err(LineagePublicationError::Binding);
    }
    let available = EvidenceLineageRepo::new(connection)
        .availability(&EvidenceRef::receipt(manifest.binding.receipt.clone())?)?;
    if available.is_available() {
        return Ok(true);
    }
    connection.with_immediate_tx(|tx| {
        let repo = EvidenceLineageRepo::new(&tx);
        let current = repo
            .projection_intent(&intent.case_id, &intent.intent_id)?
            .ok_or(LineagePublicationError::Binding)?;
        if &current != intent {
            return Err(LineageRepoError::LostProjectionOwner.into());
        }
        if current.state == ProjectionState::Running
            && !repo.recover_expired_projection_for_run_in_transaction(
                tx,
                &owner.key,
                &intent.intent_id,
                &intent.projection,
                now,
            )?
        {
            return Err(LineageRepoError::LostProjectionOwner.into());
        }
        let claim = repo.claim_projection_in_transaction(
            tx,
            &intent.case_id,
            &intent.intent_id,
            &owner.owner_id,
            now,
            persistence_sqlite::repositories::ProjectionSession::DEFAULT_LEASE_MS.get(),
        )?;
        repo.finish_projection_in_transaction(
            tx,
            &claim,
            &intent.progress,
            now,
            Some("source_unavailable"),
        )?;
        Ok(false)
    })
}
