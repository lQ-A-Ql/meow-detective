use domain::evidence_lineage::{EvidenceKind, ExecutionEvidenceLink};
use rusqlite::Transaction;

use super::{
    storage, AssertionPublication, AssertionPublicationResult, EvidenceLineageRepo,
    LineageRepoError, LineageRepoResult, ProjectionExecutionAuthority, SnapshotExecutionEvidence,
};

impl EvidenceLineageRepo<'_> {
    pub fn publish_projection_execution_in_transaction(
        &self,
        transaction: &Transaction<'_>,
        publication: &AssertionPublication<'_>,
        link: &ExecutionEvidenceLink,
        evidence: Option<&SnapshotExecutionEvidence>,
        authority: &mut ProjectionExecutionAuthority<'_, '_>,
    ) -> LineageRepoResult<AssertionPublicationResult> {
        self.require_transaction(transaction)?;
        authority.require_link(transaction, link)?;
        if link.subject().assertion_identity() != Some(publication.version.identity()) {
            return Err(LineageRepoError::Binding(
                "projection publication assertion",
            ));
        }
        if let Some(evidence) = evidence {
            evidence.require_complete()?;
        }
        authority.refresh_validation(self)?;
        let result = storage::atomic(transaction, || {
            let published =
                self.publish_body(transaction, publication, Some(&mut authority.validation))?;
            if published.created
                && publication.relation.requires_input()
                && matches!(
                    publication.version.definition().subject.kind(),
                    EvidenceKind::File
                        | EvidenceKind::Artifact
                        | EvidenceKind::Timeline
                        | EvidenceKind::Report
                        | EvidenceKind::Finding
                )
            {
                authority.validation.clear();
            }
            authority
                .validation
                .require_available(self, link.subject())?;
            authority
                .validation
                .require_receipt_inputs(self, link.subject())?;
            self.record_execution_body(
                transaction,
                link,
                publication.actor_id,
                evidence,
                Some(&mut *authority),
            )?;
            Ok(published)
        });
        authority
            .validation
            .finish(transaction.total_changes(), result.is_ok());
        result
    }
}
