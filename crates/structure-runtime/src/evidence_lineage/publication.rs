use domain::evidence_lineage::{EvidenceRef, ExecutionEvidenceLink, VerificationClaim};
use domain::structure::{RunOwner, StructureAttemptRef};
use persistence_sqlite::repositories::evidence_lineage_repo::{
    AssertionPublication, EvidenceLineageRepo, HeadExpectation, ProjectionExecutionAuthority,
    ProjectionRequest, SnapshotExecutionEvidence,
};
use rusqlite::Transaction;

use crate::structure_runtime::{ActivityDefinition, ActivityOutput};

use super::{
    manifest::{self, LineageCheckpoint},
    pages::{LineageBinding, PreparedFact},
    LineagePublicationError, LineagePublicationResult, PreparedLineage,
};

/// Called after the real activity/receipt/checkpoint writes in the same success transaction.
pub fn stage_in_transaction(
    transaction: &Transaction<'_>,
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
    let version = manifest::assertion(manifest)?;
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
            version: &version,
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
        version,
        relation: domain::evidence_lineage::LineageRelationKind::Observation,
        verification: manifest.verification.kind,
        coverage: manifest.verification.coverage.clone(),
        record: None,
    };
    record_execution(
        transaction,
        binding,
        &fact,
        prepared.snapshot.as_ref(),
        None,
    )?;
    Ok(checkpoint)
}

pub(super) fn publish_fact(
    transaction: &Transaction<'_>,
    binding: &LineageBinding,
    fact: &PreparedFact,
    evidence: Option<&SnapshotExecutionEvidence>,
    authority: &ProjectionExecutionAuthority<'_, '_>,
) -> LineagePublicationResult<()> {
    let repository = EvidenceLineageRepo::new(transaction);
    let identity = fact.version.identity();
    let head = repository.head(identity.case_id(), identity.logical_key())?;
    repository.publish_in_transaction(
        transaction,
        &AssertionPublication {
            version: &fact.version,
            relation: fact.relation,
            head: head.as_ref().map_or(HeadExpectation::Absent, |head| {
                HeadExpectation::Version(&head.identity)
            }),
            actor_id: "system",
            projections: &[],
        },
    )?;
    record_execution(transaction, binding, fact, evidence, Some(authority))
}

fn record_execution(
    transaction: &Transaction<'_>,
    binding: &LineageBinding,
    fact: &PreparedFact,
    evidence: Option<&SnapshotExecutionEvidence>,
    authority: Option<&ProjectionExecutionAuthority<'_, '_>>,
) -> LineagePublicationResult<()> {
    let link = execution_link(binding, fact)?;
    let repository = EvidenceLineageRepo::new(transaction);
    if let Some(authority) = authority {
        repository.record_projection_execution_in_transaction(
            transaction,
            &link,
            "system",
            evidence,
            authority,
        )?;
    } else if let Some(evidence) = evidence {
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
    Ok(ExecutionEvidenceLink::new(
        EvidenceRef::assertion(fact.version.identity().clone())?,
        &binding.owner.key.run_id,
        &binding.work_key,
        StructureAttemptRef {
            attempt_id: binding.owner.attempt_id.clone(),
            owner: binding.owner.owner_id.clone(),
        },
        VerificationClaim::new(
            binding.receipt.clone(),
            fact.verification,
            fact.version.definition().scope.clone(),
            fact.coverage.clone(),
        )?,
    )?)
}
