use domain::evidence_lineage::{
    AssertionSemanticVersion, EvidenceKind, EvidenceRef, ExecutionEvidenceLink,
    LineageRelationKind, ReceiptRef, VerificationClaim, VerificationKind,
};
use domain::structure::{RunOwner, StructureAttemptRef, TargetCoverage};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

use super::{LineageRepoError, LineageRepoResult, SnapshotExecutionEvidence};
mod verified;
pub use verified::VerifiedLineagePage;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SealedLineageCursor {
    pub index: u64,
    pub page_blake3: String,
}

#[derive(Serialize, Deserialize)]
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
    pub binding_blake3: String,
    pub index: u64,
    pub previous: Option<SealedLineageCursor>,
    pub facts: Vec<SealedLineageFact>,
}

/// A verified complete record stream, subsequently consumed one immutable page at a time.
pub struct SnapshotProjectionEvidence {
    evidence: SnapshotExecutionEvidence,
    binding_blake3: String,
    next: Option<SealedLineageCursor>,
}

pub struct SnapshotProjectionPage<'a> {
    projection: &'a mut SnapshotProjectionEvidence,
    prepared: &'a mut PreparedSnapshotPage,
}

#[derive(Default)]
struct SnapshotMembership {
    files: BTreeSet<String>,
    artifacts: BTreeMap<String, Option<String>>,
    timelines: BTreeMap<String, Option<String>>,
}

impl SnapshotMembership {
    fn swap(&mut self, evidence: &mut SnapshotExecutionEvidence) {
        std::mem::swap(&mut self.files, &mut evidence.files);
        std::mem::swap(&mut self.artifacts, &mut evidence.artifacts);
        std::mem::swap(&mut self.timelines, &mut evidence.timelines);
    }
}

pub struct PreparedSnapshotPage {
    cursor: Option<SealedLineageCursor>,
    next: Option<SealedLineageCursor>,
    binding_blake3: String,
    namespace: bool,
    membership: SnapshotMembership,
}

impl PreparedSnapshotPage {
    fn require_cursor(
        &self,
        projection: &SnapshotProjectionEvidence,
        next: &Option<SealedLineageCursor>,
    ) -> LineageRepoResult<()> {
        if self.cursor.is_none()
            || *next != self.cursor
            || self.binding_blake3 != projection.binding_blake3
            || self.namespace != (projection.evidence.native_kind.as_deref() == Some("namespace"))
        {
            return Err(LineageRepoError::Binding("sealed lineage page chain"));
        }
        Ok(())
    }
}

/// Temporary page membership and cursor for one SQLite write transaction.
pub struct SnapshotProjectionBatch<'a> {
    projection: &'a mut SnapshotProjectionEvidence,
    original: SnapshotMembership,
    next: Option<SealedLineageCursor>,
}

impl SnapshotProjectionBatch<'_> {
    pub fn activate(
        &mut self,
        prepared: &mut PreparedSnapshotPage,
    ) -> LineageRepoResult<&SnapshotExecutionEvidence> {
        prepared.require_cursor(self.projection, &self.next)?;
        prepared.membership.swap(&mut self.projection.evidence);
        prepared.cursor.take();
        self.next = prepared.next.take();
        Ok(&self.projection.evidence)
    }

    /// Called only after COMMIT succeeds. Membership is temporary even on success.
    pub fn committed(mut self) {
        self.projection.next = self.next.take();
    }
}

impl Drop for SnapshotProjectionBatch<'_> {
    fn drop(&mut self) {
        self.original.swap(&mut self.projection.evidence);
    }
}

impl SnapshotProjectionPage<'_> {
    pub fn evidence(&self) -> &SnapshotExecutionEvidence {
        &self.projection.evidence
    }

    pub fn committed(self) {
        self.prepared.cursor.take();
        self.projection.next = self.prepared.next.take();
    }
}

impl Drop for SnapshotProjectionPage<'_> {
    fn drop(&mut self) {
        self.prepared.membership.swap(&mut self.projection.evidence);
    }
}

impl SnapshotExecutionEvidence {
    pub fn lineage_record(&mut self, fact: &SealedLineageFact) -> LineageRepoResult<()> {
        let subject = &fact.version.definition().subject;
        match subject.kind() {
            EvidenceKind::Artifact => {
                let record = require_record(fact)?;
                let bytes = self.artifact_record(record)?;
                require_record_identity(fact, record, &bytes, "id", "data_source_id")?;
            }
            EvidenceKind::Timeline => {
                let record = require_record(fact)?;
                let bytes = self.timeline_record(record)?;
                require_record_identity(fact, record, &bytes, "id", "data_source_id")?;
            }
            EvidenceKind::File if self.native_kind.as_deref() == Some("namespace") => {
                let record = require_record(fact)?;
                let bytes = self.namespace_record(record)?;
                require_record_identity(fact, record, &bytes, "id", "data_source_id")?;
            }
            _ => {}
        }
        Ok(())
    }

    pub fn seal_lineage_projection(
        mut self,
        binding_blake3: String,
        next: Option<SealedLineageCursor>,
    ) -> LineageRepoResult<SnapshotProjectionEvidence> {
        self.finish()?;
        self.files.clear();
        self.artifacts.clear();
        self.timelines.clear();
        Ok(SnapshotProjectionEvidence {
            evidence: self,
            binding_blake3,
            next,
        })
    }
}

impl SnapshotProjectionEvidence {
    pub fn resume_page<'a>(
        &'a mut self,
        prepared: &'a mut PreparedSnapshotPage,
    ) -> LineageRepoResult<SnapshotProjectionPage<'a>> {
        prepared.require_cursor(self, &self.next)?;
        prepared.membership.swap(&mut self.evidence);
        Ok(SnapshotProjectionPage {
            projection: self,
            prepared,
        })
    }

    pub fn begin_batch(&mut self) -> SnapshotProjectionBatch<'_> {
        let mut original = SnapshotMembership::default();
        original.swap(&mut self.evidence);
        SnapshotProjectionBatch {
            next: self.next.clone(),
            projection: self,
            original,
        }
    }

    pub fn prepare_page(
        &self,
        verified: &VerifiedLineagePage,
    ) -> LineageRepoResult<PreparedSnapshotPage> {
        let page = verified.page();
        if page.binding_blake3 != self.binding_blake3 {
            return Err(LineageRepoError::Binding("sealed lineage page binding"));
        }
        let namespace = self.evidence.native_kind.as_deref() == Some("namespace");
        let mut membership = SnapshotMembership::default();
        for fact in &page.facts {
            let subject = &fact.version.definition().subject;
            if subject.kind() == EvidenceKind::File && namespace {
                membership.files.insert(
                    subject
                        .local_id()
                        .ok_or(LineageRepoError::Binding("sealed namespace file"))?
                        .into(),
                );
            } else if subject.kind() == EvidenceKind::Artifact {
                let record = require_record(fact)?;
                membership.artifacts.insert(
                    subject
                        .local_id()
                        .ok_or(LineageRepoError::Binding("sealed artifact"))?
                        .into(),
                    record["source_object_id"].as_str().map(str::to_owned),
                );
            } else if subject.kind() == EvidenceKind::Timeline {
                let record = require_record(fact)?;
                membership.timelines.insert(
                    subject
                        .local_id()
                        .ok_or(LineageRepoError::Binding("sealed timeline"))?
                        .into(),
                    record["source_object_id"].as_str().map(str::to_owned),
                );
            }
        }
        Ok(PreparedSnapshotPage {
            cursor: Some(verified.cursor().clone()),
            next: page.previous.clone(),
            binding_blake3: page.binding_blake3.clone(),
            namespace,
            membership,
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
    record_bytes: &[u8],
    id_field: &str,
    source_field: &str,
) -> LineageRepoResult<()> {
    let definition = fact.version.definition();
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
