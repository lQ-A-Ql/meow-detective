use domain::evidence_lineage::{EvidenceKind, ExecutionEvidenceLink};
use rusqlite::Transaction;

use super::prepared_projection::{PreparedProjectionBatch, PreparedProjectionItem};
use super::projection_validation::PublicationValidation;
use super::{
    storage, AssertionHeadChange, AssertionPublication, AssertionPublicationResult,
    EvidenceLineageRepo, HeadExpectation, LineageRepoError, LineageRepoResult,
    ProjectionExecutionAuthority, SnapshotExecutionEvidence,
};

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub fn publish_projection_execution_in_transaction(
        &self,
        transaction: &crate::CaseWriteTx<'_>,
        publication: &AssertionPublication<'_>,
        link: &ExecutionEvidenceLink,
        evidence: Option<&SnapshotExecutionEvidence>,
        authority: &mut ProjectionExecutionAuthority<'_, '_>,
    ) -> LineageRepoResult<AssertionPublicationResult>
    where
        M: crate::CaseWriteMode,
    {
        self.publish_projection_execution_in_transaction_raw(
            transaction.transaction(),
            publication,
            link,
            evidence,
            authority,
        )
    }

    pub(crate) fn publish_projection_execution_in_transaction_raw(
        &self,
        transaction: &Transaction<'_>,
        publication: &AssertionPublication<'_>,
        link: &ExecutionEvidenceLink,
        evidence: Option<&SnapshotExecutionEvidence>,
        authority: &mut ProjectionExecutionAuthority<'_, '_>,
    ) -> LineageRepoResult<AssertionPublicationResult>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction(transaction)?;
        authority.refresh_validation(self)?;
        let result = storage::atomic(transaction, || {
            self.publish_projection_execution_body(
                transaction,
                (
                    publication,
                    self.head(
                        publication.version.identity().case_id(),
                        publication.version.identity().logical_key(),
                    )?,
                ),
                link,
                evidence,
                authority,
                None,
            )
        });
        authority
            .validation
            .finish(transaction.total_changes(), result.is_ok());
        result
    }

    pub fn publish_prepared_projection_batch_in_transaction(
        &self,
        transaction: &crate::CaseWriteTx<'_>,
        batch: &PreparedProjectionBatch,
        actor_id: &str,
        evidence: Option<&SnapshotExecutionEvidence>,
        authority: &mut ProjectionExecutionAuthority<'_, '_>,
    ) -> LineageRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.publish_prepared_projection_batch_in_transaction_raw(
            transaction.transaction(),
            batch,
            actor_id,
            evidence,
            authority,
        )
    }

    pub(crate) fn publish_prepared_projection_batch_in_transaction_raw(
        &self,
        transaction: &Transaction<'_>,
        batch: &PreparedProjectionBatch,
        actor_id: &str,
        evidence: Option<&SnapshotExecutionEvidence>,
        authority: &mut ProjectionExecutionAuthority<'_, '_>,
    ) -> LineageRepoResult<()>
    where
        M: crate::CaseWriteMode,
    {
        self.require_transaction(transaction)?;
        if batch.binding() != authority.binding() {
            return Err(LineageRepoError::Binding("projection execution authority"));
        }
        authority.refresh_validation(self)?;
        let result = storage::atomic(transaction, || {
            for item in batch.items() {
                let identity = item.version.identity();
                let head = self.head(identity.case_id(), identity.logical_key())?;
                self.publish_projection_execution_body(
                    transaction,
                    (
                        &AssertionPublication {
                            version: &item.version,
                            relation: item.relation,
                            head: head.as_ref().map_or(HeadExpectation::Absent, |head| {
                                HeadExpectation::Version(&head.identity)
                            }),
                            actor_id,
                            projections: &[],
                        },
                        head.clone(),
                    ),
                    &item.link,
                    evidence,
                    authority,
                    Some(item),
                )?;
            }
            Ok(())
        });
        authority
            .validation
            .finish(transaction.total_changes(), result.is_ok());
        result
    }

    fn publish_projection_execution_body(
        &self,
        transaction: &Transaction<'_>,
        selected: (&AssertionPublication<'_>, Option<AssertionHeadChange>),
        link: &ExecutionEvidenceLink,
        evidence: Option<&SnapshotExecutionEvidence>,
        authority: &mut ProjectionExecutionAuthority<'_, '_>,
        prepared: Option<&PreparedProjectionItem>,
    ) -> LineageRepoResult<AssertionPublicationResult>
    where
        M: crate::CaseWriteMode,
    {
        let (publication, head) = selected;
        authority.require_link(transaction, link)?;
        if link.subject().assertion_identity() != Some(publication.version.identity()) {
            return Err(LineageRepoError::Binding(
                "projection publication assertion",
            ));
        }
        if let Some(evidence) = evidence {
            evidence.require_complete()?;
        }
        let published = self.publish_body(
            transaction,
            publication,
            PublicationValidation::Projection(&mut authority.validation, head),
            prepared,
        )?;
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
            let id = publication.version.definition().subject.canonical_id()?;
            authority.validation.invalidate_output_id(&id);
            if authority.effects.outputs.len() < 4096 {
                authority.effects.outputs.insert(id);
            } else {
                authority.effects.reset = true;
            }
        }
        authority
            .validation
            .require_published(self, publication.version)?;
        self.record_execution_body(
            transaction,
            link,
            publication.actor_id,
            evidence,
            Some(&mut *authority),
            Some(publication.version),
            prepared.map(|item| (item.link_json.as_str(), item.assertion_ref_id.as_str())),
        )?;
        Ok(published)
    }
}
