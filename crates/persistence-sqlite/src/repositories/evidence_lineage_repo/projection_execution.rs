use domain::{
    evidence_lineage::{
        EvidenceRef, ExecutionEvidenceLink, ReceiptRef, VerificationClaim, VerificationKind,
    },
    structure::{RunOwner, StructureAttemptRef, TargetCoverage},
};
use rusqlite::Transaction;
use serde::Deserialize;
use std::sync::Arc;

use super::{
    execution_activity::ExecutionActivity, EvidenceLineageRepo, LineageRepoError,
    LineageRepoResult, ProjectionClaim, ProjectionExecutionCache, ProjectionState,
    SealedLineageFact,
};
use crate::repositories::{
    source_revision_repo::SourceRevisionRepo,
    structure_activity_repo::StructureActivityRepo,
    structure_receipt_repo::{StoredStructureReceipt, StructureReceiptRepo},
};

pub const NATIVE_EXECUTION_PROJECTION: &str = "native-execution-facts-v1";

pub struct ProjectionExecutionAuthority<'tx, 'connection> {
    pub(super) transaction: &'tx Transaction<'connection>,
    pub(super) owner_identity: u64,
    pub(super) admitted_ms: u64,
    pub(super) archive_registered: bool,
    pub(super) binding: ExecutionBinding,
    pub(super) claim: ProjectionClaim,
    pub(super) receipt: Arc<StoredStructureReceipt>,
    pub(super) activity: Arc<ExecutionActivity>,
    pub(super) validation: super::projection_validation::ProjectionValidation,
    pub(super) manifest_sha256: String,
    pub(super) receipt_key: String,
    pub(super) effects: super::projection_session::ProjectionEffects,
    pub(super) session: Option<super::projection_session::SessionPage>,
}

#[derive(Clone, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ExecutionBinding {
    owner: RunOwner,
    work_key: String,
    definition_sha256: String,
    receipt: ReceiptRef,
}

impl ExecutionBinding {
    pub fn new(
        owner: RunOwner,
        work_key: String,
        definition_sha256: String,
        receipt: ReceiptRef,
    ) -> Self {
        Self {
            owner,
            work_key,
            definition_sha256,
            receipt,
        }
    }

    pub(super) fn execution_link(
        &self,
        fact: &SealedLineageFact,
    ) -> LineageRepoResult<ExecutionEvidenceLink> {
        fact.execution_link(&self.owner, &self.work_key, &self.receipt)
    }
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

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub fn projection_execution_authority<'tx, 'connection>(
        &self,
        transaction: &'tx crate::CaseWriteTx<'connection>,
        claim: &ProjectionClaim,
        now_ms: u64,
        cache: Option<ProjectionExecutionCache>,
    ) -> LineageRepoResult<ProjectionExecutionAuthority<'tx, 'connection>>
    where
        M: crate::CaseWriteMode,
    {
        let owner_identity = transaction.owner_identity();
        let transaction = transaction.transaction();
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
        if let Some(authority) = cache
            .map(|cache| cache.resume(transaction, owner_identity, &intent, now_ms))
            .transpose()?
            .flatten()
        {
            return Ok(authority);
        }
        self.build_projection_execution_authority(
            transaction,
            owner_identity,
            claim,
            intent,
            now_ms,
        )
    }

    fn build_projection_execution_authority<'tx, 'connection>(
        &self,
        transaction: &'tx Transaction<'connection>,
        owner_identity: u64,
        claim: &ProjectionClaim,
        intent: super::ProjectionIntent,
        admitted_ms: u64,
    ) -> LineageRepoResult<ProjectionExecutionAuthority<'tx, 'connection>>
    where
        M: crate::CaseWriteMode,
    {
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
        let projection_activity = Arc::new(self.execution_activity(&root)?);
        let activity_record = StructureActivityRepo::<M>::from_conn(self.conn)
            .get(
                &claim.case_id,
                &binding
                    .owner
                    .activity_run_id()
                    .map_err(|_| LineageRepoError::Binding("projection attempt"))?,
                &binding.work_key,
            )?
            .ok_or(LineageRepoError::NotFound("projection original activity"))?;
        if activity_record.definition_sha256 != binding.definition_sha256 {
            return Err(LineageRepoError::Binding("projection original definition"));
        }
        let receipt = self.projection_receipt(&binding)?;
        let dependencies = receipt.dependency_revisions().to_vec();
        let receipt_key =
            self.store_reference_body(&EvidenceRef::receipt(binding.receipt.clone())?)?;
        let validation = super::projection_validation::ProjectionValidation::new(
            dependencies,
            transaction.total_changes(),
        );
        Ok(ProjectionExecutionAuthority {
            transaction,
            owner_identity,
            binding,
            claim: claim.clone(),
            admitted_ms,
            archive_registered: false,
            receipt: Arc::new(receipt),
            activity: projection_activity,
            validation,
            manifest_sha256: intent.manifest_sha256,
            receipt_key,
            effects: Default::default(),
            session: None,
        })
    }

    fn projection_receipt(
        &self,
        binding: &ExecutionBinding,
    ) -> LineageRepoResult<StoredStructureReceipt>
    where
        M: crate::CaseWriteMode,
    {
        self.store_receipt(&binding.receipt)?;
        let receipt = StructureReceiptRepo::<M>::from_conn(self.conn)
            .get_for_run(&binding.owner, binding.receipt.id())?
            .ok_or(LineageRepoError::Binding(
                "projection execution native receipt",
            ))?;
        let attempt = StructureAttemptRef {
            attempt_id: binding.owner.attempt_id.clone(),
            owner: binding.owner.owner_id.clone(),
        };
        if receipt.attempt() != &attempt
            || SourceRevisionRepo::<M>::from_conn(self.conn)
                .dependency_revisions(receipt.source_revision())?
                != receipt.dependency_revisions()
        {
            return Err(LineageRepoError::Binding(
                "projection execution receipt binding",
            ));
        }
        Ok(receipt)
    }
}

impl ProjectionExecutionAuthority<'_, '_> {
    pub fn binding(&self) -> &ExecutionBinding {
        &self.binding
    }

    pub(super) fn refresh_validation<M: crate::CaseWriteMode>(
        &mut self,
        repository: &EvidenceLineageRepo<'_, M>,
    ) -> LineageRepoResult<()> {
        if self.validation.refresh(self.transaction.total_changes()) {
            self.effects.reset = true;
            super::receipt_validation::resolve(repository.conn, &self.binding.receipt)?;
            repository
                .store_reference_body(&EvidenceRef::receipt(self.binding.receipt.clone())?)?;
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
