use domain::evidence_lineage::{
    AssertionSemanticVersion, EvidenceKind, EvidenceRef, ExecutionEvidenceLink,
    LineageRelationKind, ReceiptRef, VerificationClaim, VerificationKind,
};
use domain::structure::{RunOwner, StructureAttemptRef, TargetCoverage};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use super::{LineageRepoError, LineageRepoResult, SnapshotExecutionEvidence};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SealedLineageCursor {
    pub index: u64,
    pub page_sha256: String,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SealedLineageFact {
    pub version: AssertionSemanticVersion,
    pub relation: LineageRelationKind,
    pub verification: VerificationKind,
    pub coverage: Option<TargetCoverage>,
    pub record: Option<serde_json::Value>,
}

impl SealedLineageFact {
    pub fn execution_link(
        &self,
        owner: &RunOwner,
        work_key: &str,
        receipt: &ReceiptRef,
    ) -> LineageRepoResult<ExecutionEvidenceLink> {
        Ok(ExecutionEvidenceLink::new(
            EvidenceRef::assertion(self.version.identity().clone())?,
            &owner.key.run_id,
            work_key,
            StructureAttemptRef {
                attempt_id: owner.attempt_id.clone(),
                owner: owner.owner_id.clone(),
            },
            VerificationClaim::new(
                receipt.clone(),
                self.verification,
                self.version.definition().scope.clone(),
                self.coverage.clone(),
            )?,
        )?)
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SealedLineagePage {
    pub binding_sha256: String,
    pub index: u64,
    pub previous: Option<SealedLineageCursor>,
    pub facts: Vec<SealedLineageFact>,
}

/// A verified complete record stream, subsequently consumed one immutable page at a time.
pub struct SnapshotProjectionEvidence {
    evidence: SnapshotExecutionEvidence,
    binding_sha256: String,
    next: Option<SealedLineageCursor>,
}

pub struct SnapshotProjectionPage<'a> {
    projection: &'a mut SnapshotProjectionEvidence,
    next: Option<SealedLineageCursor>,
}

impl SnapshotProjectionPage<'_> {
    pub fn evidence(&self) -> &SnapshotExecutionEvidence {
        &self.projection.evidence
    }

    pub fn committed(self) {
        self.projection.next = self.next;
    }
}

impl SnapshotExecutionEvidence {
    pub fn lineage_record(&mut self, fact: &SealedLineageFact) -> LineageRepoResult<()> {
        let subject = &fact.version.definition().subject;
        match subject.kind() {
            EvidenceKind::Artifact => {
                let record = require_record(fact)?;
                self.artifact_record(record)?;
                require_record_identity(fact, record, "id", "data_source_id")?;
            }
            EvidenceKind::Timeline => {
                let record = require_record(fact)?;
                self.timeline_record(record)?;
                require_record_identity(fact, record, "id", "data_source_id")?;
            }
            EvidenceKind::File if self.native_kind.as_deref() == Some("namespace") => {
                let record = require_record(fact)?;
                self.namespace_record(record)?;
                require_record_identity(fact, record, "id", "data_source_id")?;
            }
            _ => {}
        }
        Ok(())
    }

    pub fn seal_lineage_projection(
        mut self,
        binding_sha256: String,
        next: Option<SealedLineageCursor>,
    ) -> LineageRepoResult<SnapshotProjectionEvidence> {
        self.finish()?;
        self.files.clear();
        self.artifacts.clear();
        self.timelines.clear();
        Ok(SnapshotProjectionEvidence {
            evidence: self,
            binding_sha256,
            next,
        })
    }
}

impl SnapshotProjectionEvidence {
    pub fn page<'a>(
        &'a mut self,
        page: &SealedLineagePage,
    ) -> LineageRepoResult<SnapshotProjectionPage<'a>> {
        let digest = hex::encode(Sha256::digest(serde_json::to_vec(page)?));
        if self.next.as_ref()
            != Some(&SealedLineageCursor {
                index: page.index,
                page_sha256: digest,
            })
            || page.binding_sha256 != self.binding_sha256
        {
            return Err(LineageRepoError::Binding("sealed lineage page chain"));
        }
        self.evidence.files.clear();
        self.evidence.artifacts.clear();
        self.evidence.timelines.clear();
        for fact in &page.facts {
            let subject = &fact.version.definition().subject;
            if subject.kind() == EvidenceKind::File
                && self.evidence.native_kind.as_deref() == Some("namespace")
            {
                self.evidence.files.insert(
                    subject
                        .local_id()
                        .ok_or(LineageRepoError::Binding("sealed namespace file"))?
                        .into(),
                );
            } else if subject.kind() == EvidenceKind::Artifact {
                let record = require_record(fact)?;
                self.evidence.artifacts.insert(
                    subject
                        .local_id()
                        .ok_or(LineageRepoError::Binding("sealed artifact"))?
                        .into(),
                    record["source_object_id"].as_str().map(str::to_owned),
                );
            } else if subject.kind() == EvidenceKind::Timeline {
                let record = require_record(fact)?;
                self.evidence.timelines.insert(
                    subject
                        .local_id()
                        .ok_or(LineageRepoError::Binding("sealed timeline"))?
                        .into(),
                    record["source_object_id"].as_str().map(str::to_owned),
                );
            }
        }
        Ok(SnapshotProjectionPage {
            projection: self,
            next: page.previous.clone(),
        })
    }
}

fn require_record(fact: &SealedLineageFact) -> LineageRepoResult<&serde_json::Value> {
    fact.record
        .as_ref()
        .ok_or(LineageRepoError::Binding("sealed lineage record body"))
}

fn require_record_identity(
    fact: &SealedLineageFact,
    record: &serde_json::Value,
    id_field: &str,
    source_field: &str,
) -> LineageRepoResult<()> {
    let definition = fact.version.definition();
    let record_bytes = if definition.subject.kind() == EvidenceKind::File {
        serde_json::to_vec(&serde_json::from_value::<domain::FileEntry>(
            record.clone(),
        )?)?
    } else if definition.subject.kind() == EvidenceKind::Artifact {
        super::snapshot_evidence::artifact_bytes(record)?
    } else {
        serde_json::to_vec(record)?
    };
    if record[id_field].as_str() != definition.subject.local_id()
        || record[source_field].as_str()
            != definition
                .subject
                .source()
                .map(|source| source.source_id.as_str())
        || definition.payload["recordSha256"].as_str()
            != Some(hex::encode(Sha256::digest(record_bytes)).as_str())
    {
        return Err(LineageRepoError::Binding("sealed lineage record identity"));
    }
    Ok(())
}
