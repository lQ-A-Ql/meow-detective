use domain::evidence_lineage::{
    EvidenceKind, EvidenceRef, EvidenceScope, ExecutionEvidenceLink, VerificationKind,
};
use domain::structure::{RunKey, RunOwner, SnapshotAnalysisReceipt};
use serde::Deserialize;

use super::execution_activity::ExecutionActivity;
use super::{EvidenceLineageRepo, LineageRepoError, LineageRepoResult, SnapshotExecutionEvidence};
use crate::repositories::structure_run_repo::StructureRunRepo;

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Checkpoint {
    native_kind: Option<String>,
    analysis_profile: Option<String>,
    reference: Reference,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Reference {
    receipt_id: String,
    source_id: String,
    output_sha256: String,
}

impl EvidenceLineageRepo<'_> {
    pub(super) fn require_snapshot_claim(
        &self,
        link: &ExecutionEvidenceLink,
        receipt: &SnapshotAnalysisReceipt,
        activity: &ExecutionActivity,
        evidence: Option<&SnapshotExecutionEvidence>,
    ) -> LineageRepoResult<()> {
        if receipt.target_id
            != activity
                .subject
                .identity()
                .map_err(|_| LineageRepoError::Invalid("activity subject"))?
        {
            return Err(LineageRepoError::Binding("snapshot analysis subject"));
        }
        let claim = link.verification();
        let subject = self.snapshot_subject(link)?;
        let Some(evidence) = evidence else {
            return if claim.kind() == VerificationKind::MetadataAnalysis
                && claim.scope() == &EvidenceScope::subject()
                && matches!(
                    subject.kind(),
                    EvidenceKind::SourceRevision
                        | EvidenceKind::ObjectVersion
                        | EvidenceKind::Observation
                        | EvidenceKind::Target
                ) {
                Ok(())
            } else {
                Err(LineageRepoError::Binding(
                    "snapshot claim requires native verification materials",
                ))
            };
        };
        evidence.require_complete()?;
        if evidence.receipt != *receipt
            || receipt.input_capability_ids != activity.work.input_capability_versions
            || receipt.verifier_id != activity.work.adapter_id
            || receipt.policy_version != activity.work.policy_version
        {
            return Err(LineageRepoError::Binding(
                "snapshot lineage evidence receipt",
            ));
        }
        self.require_snapshot_checkpoint(link, evidence)?;
        match claim.kind() {
            VerificationKind::NamespaceCoverage => {
                require_namespace_claim(link, &subject, evidence)?;
            }
            VerificationKind::NativeConsistency => {
                self.require_native_consistency(link, &subject, evidence)?;
            }
            VerificationKind::MetadataAnalysis => {
                if claim.scope() != &EvidenceScope::subject() {
                    return Err(LineageRepoError::Binding("metadata analysis scope"));
                }
                if subject.kind() == EvidenceKind::Artifact {
                    self.require_artifact_claim(link, &subject, evidence)?;
                } else if subject.kind() == EvidenceKind::Timeline {
                    self.require_timeline_claim(link, &subject, evidence)?;
                } else if !matches!(
                    subject.kind(),
                    EvidenceKind::SourceRevision
                        | EvidenceKind::ObjectVersion
                        | EvidenceKind::Observation
                        | EvidenceKind::Target
                ) {
                    return Err(LineageRepoError::Binding("metadata output subject"));
                }
            }
            _ => return Err(LineageRepoError::Binding("snapshot verification kind")),
        }
        Ok(())
    }

    fn snapshot_subject(&self, link: &ExecutionEvidenceLink) -> LineageRepoResult<EvidenceRef> {
        if let Some(identity) = link.subject().assertion_identity() {
            Ok(self
                .version(identity.case_id(), identity.version_id())?
                .ok_or(LineageRepoError::NotFound("snapshot assertion"))?
                .version
                .definition()
                .subject
                .clone())
        } else {
            Ok(link.subject().clone())
        }
    }

    fn require_native_consistency(
        &self,
        link: &ExecutionEvidenceLink,
        subject: &EvidenceRef,
        evidence: &SnapshotExecutionEvidence,
    ) -> LineageRepoResult<()> {
        if link.verification().scope() != &EvidenceScope::subject()
            || link.verification().coverage().is_some()
        {
            return Err(LineageRepoError::Binding("native consistency scope"));
        }
        if evidence.native_kind.as_deref() == Some("namespace") {
            return if subject.kind() == EvidenceKind::File
                && subject
                    .local_id()
                    .is_some_and(|id| evidence.files.contains(id))
            {
                Ok(())
            } else {
                Err(LineageRepoError::Binding("native namespace membership"))
            };
        }
        let identity = link
            .subject()
            .assertion_identity()
            .ok_or(LineageRepoError::Binding("native consistency assertion"))?;
        let record = self
            .version(identity.case_id(), identity.version_id())?
            .ok_or(LineageRepoError::NotFound("native consistency assertion"))?;
        evidence
            .native_consistency
            .as_ref()
            .ok_or(LineageRepoError::Binding("native consistency output"))?
            .require_fact(record.version.definition())
    }

    fn require_snapshot_checkpoint(
        &self,
        link: &ExecutionEvidenceLink,
        evidence: &SnapshotExecutionEvidence,
    ) -> LineageRepoResult<()> {
        let owner = RunOwner {
            key: RunKey {
                case_id: link.subject().case_id().into(),
                run_id: link.run_id().into(),
            },
            attempt_id: link.attempt().attempt_id.clone(),
            owner_id: link.attempt().owner.clone(),
        };
        let saved = StructureRunRepo::new(self.conn)
            .get_checkpoint(
                &owner.key,
                &owner.attempt_id,
                link.work_key(),
                &evidence.receipt.id,
            )
            .map_err(|_| LineageRepoError::Binding("snapshot output checkpoint"))?
            .ok_or(LineageRepoError::NotFound("snapshot output checkpoint"))?;
        let stored: Checkpoint = serde_json::from_value(saved.payload)?;
        if stored.native_kind != evidence.native_kind
            || stored.analysis_profile != evidence.analysis_profile
            || stored.reference.receipt_id != evidence.receipt.id
            || stored.reference.source_id != evidence.receipt.source_revision.source_id
            || stored.reference.output_sha256 != evidence.receipt.output_sha256
        {
            return Err(LineageRepoError::Binding("snapshot checkpoint identity"));
        }
        Ok(())
    }

    fn require_artifact_claim(
        &self,
        link: &ExecutionEvidenceLink,
        subject: &EvidenceRef,
        evidence: &SnapshotExecutionEvidence,
    ) -> LineageRepoResult<()> {
        if evidence.analysis_profile.as_deref() != Some("native-processing") {
            return Err(LineageRepoError::Binding("artifact analysis profile"));
        }
        let input = subject
            .local_id()
            .and_then(|id| evidence.artifacts.get(id))
            .ok_or(LineageRepoError::Binding("artifact output membership"))?;
        if let Some(file_id) = input {
            let identity = link
                .subject()
                .assertion_identity()
                .ok_or(LineageRepoError::Binding("artifact assertion"))?;
            let record = self
                .version(identity.case_id(), identity.version_id())?
                .ok_or(LineageRepoError::NotFound("artifact assertion"))?;
            if !record
                .version
                .definition()
                .fixed_inputs
                .iter()
                .any(|input| {
                    input.kind() == EvidenceKind::File
                        && input.local_id() == Some(file_id.as_str())
                        && input.source() == Some(&evidence.receipt.source_revision)
                        && input.generation() == subject.generation()
                })
            {
                return Err(LineageRepoError::Binding("artifact source file"));
            }
        }
        Ok(())
    }

    fn require_timeline_claim(
        &self,
        link: &ExecutionEvidenceLink,
        subject: &EvidenceRef,
        evidence: &SnapshotExecutionEvidence,
    ) -> LineageRepoResult<()> {
        let parent = subject
            .local_id()
            .and_then(|id| evidence.timelines.get(id))
            .and_then(Option::as_deref)
            .ok_or(LineageRepoError::Binding("timeline output membership"))?;
        let identity = link
            .subject()
            .assertion_identity()
            .ok_or(LineageRepoError::Binding("timeline assertion"))?;
        let stored = self
            .version(identity.case_id(), identity.version_id())?
            .ok_or(LineageRepoError::NotFound("timeline assertion"))?;
        let definition = stored.version.definition();
        let [input] = definition.fixed_inputs.as_slice() else {
            return Err(LineageRepoError::Binding("timeline unique parent"));
        };
        let valid = match input.kind() {
            EvidenceKind::File | EvidenceKind::Artifact => {
                input.local_id() == Some(parent) && input.generation() == subject.generation()
            }
            EvidenceKind::SourceRevision => {
                parent == evidence.receipt.source_revision.source_id
                    && input.source() == Some(&evidence.receipt.source_revision)
                    && definition.payload["sourceEventReason"]
                        .as_str()
                        .is_some_and(|value| !value.is_empty())
            }
            _ => false,
        };
        if !valid {
            return Err(LineageRepoError::Binding("timeline parent identity"));
        }
        Ok(())
    }
}

fn require_namespace_claim(
    link: &ExecutionEvidenceLink,
    subject: &EvidenceRef,
    evidence: &SnapshotExecutionEvidence,
) -> LineageRepoResult<()> {
    let claim = link.verification();
    if evidence.native_kind.as_deref() != Some("namespace")
        || evidence.coverage.is_none()
        || claim.coverage() != evidence.coverage.as_ref()
        || Some(claim.scope()) != evidence.namespace_scope.as_ref()
        || !matches!(subject.kind(), EvidenceKind::Target | EvidenceKind::File)
        || (subject.kind() == EvidenceKind::File
            && !subject
                .local_id()
                .is_some_and(|id| evidence.files.contains(id)))
    {
        return Err(LineageRepoError::Binding(
            "namespace claim exact membership or coverage",
        ));
    }
    Ok(())
}
