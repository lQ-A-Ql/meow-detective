use domain::evidence_lineage::{AssertionDefinition, Confidence, EvidenceKind};
use domain::structure::{
    NativeObservation, SnapshotAnalysisReceipt, SourceCaptureRef, SourceRevisionRef,
    StorageObjectVersion,
};
use serde::Deserialize;
use serde_json::Value;

use super::super::{LineageRepoError, LineageRepoResult};

pub(in crate::repositories::evidence_lineage_repo) struct NativeConsistencyEvidence {
    source: SourceRevisionRef,
    observations: Vec<NativeObservation>,
    mapping: Option<StorageObjectVersion>,
    members: Vec<super::native_members::MemberEvidence>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ObservationOutput {
    capture: SourceCaptureRef,
    observations: Vec<NativeObservation>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct MappingOutput {
    capture: SourceCaptureRef,
    version: StorageObjectVersion,
}

#[derive(Deserialize)]
struct CephOutput {
    operation: String,
    result: Value,
}

impl NativeConsistencyEvidence {
    pub(super) fn new(
        receipt: &SnapshotAnalysisReceipt,
        kind: &str,
        payload: &Value,
    ) -> LineageRepoResult<Option<Self>> {
        let value = match kind {
            "observation" => {
                let output: ObservationOutput = serde_json::from_value(payload.clone())?;
                Self {
                    source: output.capture.source,
                    observations: output.observations,
                    mapping: None,
                    members: vec![],
                }
            }
            "derived" => Self::mapping(payload, true)?,
            "ceph" => {
                let output: CephOutput = serde_json::from_value(payload.clone())?;
                if output.operation != "rbd" {
                    return Ok(None);
                }
                Self::mapping(&output.result, false)?
            }
            _ => return Ok(None),
        };
        if value.source != receipt.source_revision {
            return Err(LineageRepoError::Binding("native consistency source"));
        }
        Ok(Some(value))
    }

    pub(in crate::repositories::evidence_lineage_repo) fn require_fact(
        &self,
        fact: &AssertionDefinition,
    ) -> LineageRepoResult<()> {
        if fact.subject.kind() == EvidenceKind::SourceRevision {
            if fact.subject.source() != Some(&self.source) {
                return Err(LineageRepoError::Binding("native fact source"));
            }
            for observation in &self.observations {
                let confidence = if observation.native_checksum_verified {
                    Confidence::Corroborated
                } else {
                    Confidence::Candidate
                };
                if fact.payload == serde_json::to_value(observation)?
                    && fact.native_versions == [observation.version.clone()]
                    && fact.confidence == confidence
                {
                    return Ok(());
                }
            }
        }
        let version = self
            .mapping
            .as_ref()
            .ok_or(LineageRepoError::Binding("native fact observation"))?;
        let matches_subject = match fact.subject.kind() {
            EvidenceKind::SourceRevision => {
                fact.subject.source() == Some(&self.source)
                    && fact.payload
                        == serde_json::json!({
                            "objectVersion":version.id,"mappingSha256":version.mapping_sha256,
                        })
            }
            EvidenceKind::ObjectVersion => {
                fact.subject.object_version_id() == Some(&version.id)
                    && if fact.predicate == "native-derived-member" {
                        self.members.iter().any(|member| member.matches(fact))
                    } else {
                        fact.payload == serde_json::to_value(version)?
                    }
            }
            _ => false,
        };
        if !matches_subject
            || !fact
                .native_versions
                .iter()
                .all(|item| version.native_versions.contains(item))
            || !version
                .native_versions
                .iter()
                .all(|item| fact.native_versions.contains(item))
            || fact.confidence != Confidence::Corroborated
        {
            return Err(LineageRepoError::Binding("native fact mapping or version"));
        }
        Ok(())
    }

    fn mapping(payload: &Value, derived: bool) -> LineageRepoResult<Self> {
        let output: MappingOutput = serde_json::from_value(payload.clone())?;
        let members = if derived {
            super::native_members::collect(payload)?
        } else {
            vec![]
        };
        Ok(Self {
            source: output.capture.source,
            observations: vec![],
            mapping: Some(output.version),
            members,
        })
    }
}
