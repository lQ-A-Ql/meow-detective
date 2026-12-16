use domain::evidence_lineage::ExecutionEvidenceLink;
use domain::structure::RunOwner;
use persistence_sqlite::repositories::AssertionPublication;
use persistence_sqlite::repositories::EvidenceLineageRepo;
use persistence_sqlite::repositories::HeadExpectation;
use persistence_sqlite::repositories::ProjectionRequest;
use persistence_sqlite::repositories::SnapshotExecutionEvidence;
use persistence_sqlite::CaseWriteTx;

use crate::structure_runtime::{ActivityDefinition, ActivityOutput};

use super::{
    manifest::{self, LineageCheckpoint},
    pages::{LineageBinding, PreparedFact},
    LineagePublicationError, LineagePublicationResult, PreparedLineage,
};

/// Called after the real activity/receipt/checkpoint writes in the same success transaction.
pub fn stage_in_transaction(
    transaction: &CaseWriteTx<'_>,
    owner: &RunOwner,
    activity: &ActivityDefinition,
    output: &ActivityOutput,
    prepared: &PreparedLineage,
) -> LineagePublicationResult<LineageCheckpoint> {
    let manifest = prepared.manifest();
    let binding = &manifest.binding;
    if binding.owner != *owner
        || binding.work_key
            != activity
                .key()
                .map_err(|_| LineagePublicationError::Binding)?
        || binding.definition_sha256
            != activity
                .definition_digest()
                .map_err(|_| LineagePublicationError::Binding)?
        || binding.receipt.id() != output.proof.id()
    {
        return Err(LineagePublicationError::Binding);
    }
    let checkpoint = prepared.checkpoint()?;
    let version = &prepared.pages.identity.version;
    let repository = EvidenceLineageRepo::new(transaction);
    repository.record_receipt_in_transaction(transaction, &binding.receipt)?;
    let mut projections = vec![ProjectionRequest {
        projection: manifest::PROJECTION.into(),
    }];
    if manifest::has_investigation(manifest) {
        projections.push(ProjectionRequest {
            projection: manifest::INVESTIGATION.into(),
        });
    }
    let published = repository.publish_in_transaction(
        transaction,
        &AssertionPublication {
            version,
            relation: domain::evidence_lineage::LineageRelationKind::Observation,
            head: HeadExpectation::Preserve,
            actor_id: "system",
            projections: &projections,
        },
    )?;
    if !published
        .projection_intent_ids
        .contains(&checkpoint.intent_id)
    {
        return Err(LineagePublicationError::Binding);
    }
    let fact = PreparedFact {
        version: version.clone(),
        relation: domain::evidence_lineage::LineageRelationKind::Observation,
        verification: manifest.verification.kind,
        coverage: manifest.verification.coverage.clone(),
        record: None,
    };
    record_execution(transaction, binding, &fact, prepared.snapshot.as_ref())?;
    Ok(checkpoint)
}

fn record_execution(
    transaction: &CaseWriteTx<'_>,
    binding: &LineageBinding,
    fact: &PreparedFact,
    evidence: Option<&SnapshotExecutionEvidence>,
) -> LineagePublicationResult<()> {
    let link = execution_link(binding, fact)?;
    let repository = EvidenceLineageRepo::new(transaction);
    if let Some(evidence) = evidence {
        repository.record_snapshot_execution_in_transaction(
            transaction,
            &link,
            "system",
            evidence,
        )?;
    } else {
        repository.record_execution_in_transaction(transaction, &link, "system")?;
    }
    Ok(())
}

pub(super) fn execution_link(
    binding: &LineageBinding,
    fact: &PreparedFact,
) -> LineagePublicationResult<ExecutionEvidenceLink> {
    Ok(fact.execution_link(&binding.owner, &binding.work_key, &binding.receipt)?)
}
