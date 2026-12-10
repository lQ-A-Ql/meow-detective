use domain::{
    evidence_lineage::{
        EvidenceRef, ExecutionEvidenceLink, ReceiptRef, VerificationClaim, VerificationKind,
    },
    structure::{RunOwner, StructureAttemptRef, TargetCoverage},
};
use rusqlite::Transaction;
use serde::Deserialize;

use super::{
    EvidenceLineageRepo, LineageRepoError, LineageRepoResult, ProjectionClaim, ProjectionState,
};
use crate::repositories::structure_activity_repo::StructureActivityRepo;

pub const NATIVE_EXECUTION_PROJECTION: &str = "native-execution-facts-v1";

pub struct ProjectionExecutionAuthority<'tx, 'connection> {
    transaction: &'tx Transaction<'connection>,
    binding: ExecutionBinding,
    pub(super) validation: super::projection_validation::ProjectionValidation,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ExecutionBinding {
    owner: RunOwner,
    work_key: String,
    definition_sha256: String,
    receipt: ReceiptRef,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ManifestPayload {
    manifest: Manifest,
}

#[derive(Deserialize)]
struct Manifest {
    binding: ExecutionBinding,
    verification: ManifestVerification,
}

#[derive(Deserialize)]
struct ManifestVerification {
    kind: VerificationKind,
    scope: domain::evidence_lineage::EvidenceScope,
    coverage: Option<TargetCoverage>,
}

impl EvidenceLineageRepo<'_> {
    pub fn projection_execution_authority<'tx, 'connection>(
        &self,
        transaction: &'tx Transaction<'connection>,
        claim: &ProjectionClaim,
        now_ms: u64,
    ) -> LineageRepoResult<ProjectionExecutionAuthority<'tx, 'connection>> {
        self.require_transaction(transaction)?;
        let intent = self
            .projection_intent(&claim.case_id, &claim.intent_id)?
            .ok_or(LineageRepoError::NotFound("projection execution intent"))?;
        if intent.projection != NATIVE_EXECUTION_PROJECTION
            || intent.state != ProjectionState::Running
            || intent.claim.as_ref() != Some(claim)
            || intent.lease_until_ms.is_none_or(|until| until <= now_ms)
        {
            return Err(LineageRepoError::LostProjectionOwner);
        }
        let assertion = self
            .version(&claim.case_id, &intent.assertion_version_id)?
            .ok_or(LineageRepoError::NotFound("projection execution manifest"))?;
        let definition = assertion.version.definition();
        if definition.predicate != "sealed-native-execution-facts"
            || definition.assessment_rule != "sealed-native-lineage-pages-v1"
            || intent.manifest_sha256
                != domain::structure::canonical_identity_digest(
                    "evidence-lineage-publication-manifest-v1",
                    &(&assertion.version, assertion.relation),
                )?
        {
            return Err(LineageRepoError::Binding("projection execution manifest"));
        }
        let payload: ManifestPayload = serde_json::from_value(definition.payload.clone())?;
        let binding = payload.manifest.binding;
        let verification = payload.manifest.verification;
        let root = ExecutionEvidenceLink::new(
            EvidenceRef::assertion(assertion.version.identity().clone())?,
            &binding.owner.key.run_id,
            &binding.work_key,
            StructureAttemptRef {
                attempt_id: binding.owner.attempt_id.clone(),
                owner: binding.owner.owner_id.clone(),
            },
            VerificationClaim::new(
                binding.receipt.clone(),
                verification.kind,
                verification.scope,
                verification.coverage,
            )?,
        )?;
        if binding.owner.key.case_id != claim.case_id
            || definition.subject.source() != Some(binding.receipt.generation().source_revision())
            || self.execution_link(&claim.case_id, root.id())?.as_ref() != Some(&root)
        {
            return Err(LineageRepoError::Binding("projection original execution"));
        }
        self.execution_activity(&root)?;
        let activity = StructureActivityRepo::new(self.conn)
            .get(
                &claim.case_id,
                &binding
                    .owner
                    .activity_run_id()
                    .map_err(|_| LineageRepoError::Binding("projection attempt"))?,
                &binding.work_key,
            )?
            .ok_or(LineageRepoError::NotFound("projection original activity"))?;
        if activity.definition_sha256 != binding.definition_sha256 {
            return Err(LineageRepoError::Binding("projection original definition"));
        }
        super::receipt_validation::resolve(self.conn, &binding.receipt)?;
        let dependencies = self
            .native_receipt(&binding.receipt)?
            .dependency_revisions()
            .to_vec();
        Ok(ProjectionExecutionAuthority {
            transaction,
            binding,
            validation: super::projection_validation::ProjectionValidation::new(
                dependencies,
                transaction.total_changes(),
            ),
        })
    }
}

impl ProjectionExecutionAuthority<'_, '_> {
    pub(super) fn refresh_validation(
        &mut self,
        repository: &EvidenceLineageRepo<'_>,
    ) -> LineageRepoResult<()> {
        if self.validation.refresh(self.transaction.total_changes()) {
            super::receipt_validation::resolve(repository.conn, &self.binding.receipt)?;
        }
        Ok(())
    }

    pub(super) fn require_link(
        &self,
        transaction: &Transaction<'_>,
        link: &ExecutionEvidenceLink,
    ) -> LineageRepoResult<()> {
        if !std::ptr::eq(self.transaction, transaction)
            || link.subject().case_id() != self.binding.owner.key.case_id
            || link.run_id() != self.binding.owner.key.run_id
            || link.work_key() != self.binding.work_key
            || link.attempt().attempt_id != self.binding.owner.attempt_id
            || link.attempt().owner != self.binding.owner.owner_id
            || link.verification().receipt() != &self.binding.receipt
        {
            return Err(LineageRepoError::Binding("projection execution authority"));
        }
        Ok(())
    }
}
