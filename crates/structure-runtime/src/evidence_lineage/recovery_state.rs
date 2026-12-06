use domain::{evidence_lineage::EvidenceRef, structure::RunOwner};
use persistence_sqlite::repositories::evidence_lineage_repo::{
    EvidenceLineageRepo, LineageRepoError, ProjectionIntent, ProjectionState,
};
use rusqlite::{Connection, Transaction, TransactionBehavior};

use super::{LineageManifest, LineagePublicationError, LineagePublicationResult};

pub(super) fn prepare(
    connection: &Connection,
    owner: &RunOwner,
    intent: &ProjectionIntent,
    manifest: &LineageManifest,
    now: u64,
) -> LineagePublicationResult<bool> {
    if manifest.binding.owner.key != owner.key {
        return Err(LineagePublicationError::Binding);
    }
    if intent.state == ProjectionState::Running {
        let tx = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
        if !EvidenceLineageRepo::new(&tx).recover_expired_projection_for_run_in_transaction(
            &tx,
            &owner.key,
            &intent.intent_id,
            &intent.projection,
            now,
        )? {
            return Err(LineageRepoError::LostProjectionOwner.into());
        }
        tx.commit().map_err(persistence_sqlite::DbError::from)?;
    }
    let available = EvidenceLineageRepo::new(connection)
        .availability(&EvidenceRef::receipt(manifest.binding.receipt.clone())?)?;
    if available.is_available() {
        return Ok(true);
    }
    let tx = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)
        .map_err(persistence_sqlite::DbError::from)?;
    let repo = EvidenceLineageRepo::new(&tx);
    let claim = repo.claim_projection_in_transaction(
        &tx,
        &intent.case_id,
        &intent.intent_id,
        &owner.owner_id,
        now,
        super::projection::LEASE_MS,
    )?;
    repo.finish_projection_in_transaction(
        &tx,
        &claim,
        &intent.progress,
        now,
        Some("source_unavailable"),
    )?;
    tx.commit().map_err(persistence_sqlite::DbError::from)?;
    Ok(false)
}
