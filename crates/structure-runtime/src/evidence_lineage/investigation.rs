use persistence_sqlite::repositories::evidence_lineage_repo::EvidenceLineageRepo;
use rusqlite::{Connection, Transaction, TransactionBehavior};

use super::{projection, LineagePublicationError, LineagePublicationResult, RecoveredLineage};

impl RecoveredLineage {
    pub(crate) fn record_investigation_failure(
        &self,
        connection: &Connection,
    ) -> LineagePublicationResult<()> {
        let claim = self
            .claim
            .as_ref()
            .ok_or(LineagePublicationError::Binding)?;
        let tx = Transaction::new_unchecked(connection, TransactionBehavior::Immediate)
            .map_err(persistence_sqlite::DbError::from)?;
        let repo = EvidenceLineageRepo::new(&tx);
        let saved = repo
            .projection_intent(&claim.case_id, &claim.intent_id)?
            .ok_or(LineagePublicationError::Binding)?;
        if !self.investigation || saved.progress.completed_items != self.completed_pages {
            return Err(LineagePublicationError::Binding);
        }
        repo.finish_projection_in_transaction(
            &tx,
            claim,
            &saved.progress,
            projection::now_ms()?,
            Some("investigation_write_failed"),
        )?;
        tx.commit().map_err(persistence_sqlite::DbError::from)?;
        Ok(())
    }
}
