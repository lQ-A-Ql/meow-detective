mod analysis;
mod namespace;
mod native;
mod native_members;
pub use analysis::AnalysisRecordSetVerifier;

use std::collections::{BTreeMap, BTreeSet};

use domain::evidence_lineage::{EvidenceRef, EvidenceScope};
use domain::structure::{SnapshotAnalysisReceipt, TargetCoverage};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::{LineageRepoError, LineageRepoResult};

pub struct SnapshotExecutionEvidence {
    pub(super) receipt: SnapshotAnalysisReceipt,
    pub(super) native_kind: Option<String>,
    pub(super) analysis_profile: Option<String>,
    pub(super) coverage: Option<TargetCoverage>,
    pub(super) namespace_scope: Option<EvidenceScope>,
    pub(super) files: BTreeSet<String>,
    pub(super) artifacts: BTreeMap<String, Option<String>>,
    pub(super) timelines: BTreeMap<String, Option<String>>,
    pub(super) native_consistency: Option<native::NativeConsistencyEvidence>,
    namespace: Option<namespace::NamespaceEvidence>,
    analysis: Option<AnalysisRecordSetVerifier>,
    timeline: Option<AnalysisRecordSetVerifier>,
    complete: bool,
}

impl SnapshotExecutionEvidence {
    pub fn native(
        receipt: &SnapshotAnalysisReceipt,
        kind: &str,
        payload: &Value,
    ) -> LineageRepoResult<Self> {
        if !matches!(
            kind,
            "catalog"
                | "published_catalog"
                | "observation"
                | "derived"
                | "ceph"
                | "namespace"
                | "unlocked_catalog"
        ) {
            return Err(LineageRepoError::Binding("native lineage output kind"));
        }
        let mut value = Self::new(receipt, payload)?;
        value.native_kind = Some(kind.into());
        value.native_consistency = native::NativeConsistencyEvidence::new(receipt, kind, payload)?;
        if kind == "namespace" {
            let (namespace, coverage) = namespace::NamespaceEvidence::new(receipt, payload)?;
            let coverage = TargetCoverage::Namespace(coverage);
            value.namespace_scope = Some(EvidenceScope::for_coverage(&coverage)?);
            value.coverage = Some(coverage);
            value.namespace = Some(namespace);
            value.complete = false;
        }
        Ok(value)
    }

    pub fn analysis(
        receipt: &SnapshotAnalysisReceipt,
        profile: &str,
        payload: &Value,
    ) -> LineageRepoResult<Self> {
        let mut value = Self::new(receipt, payload)?;
        value.analysis_profile = Some(profile.into());
        if profile == "native-processing" {
            value.analysis = AnalysisRecordSetVerifier::new(receipt, payload, "artifacts")?;
            value.timeline = AnalysisRecordSetVerifier::new(receipt, payload, "timeline")?;
            value.complete = value.analysis.is_none() && value.timeline.is_none();
        }
        Ok(value)
    }

    pub fn namespace_record(&mut self, payload: &Value) -> LineageRepoResult<Vec<u8>> {
        self.complete = false;
        self.namespace
            .as_mut()
            .ok_or(LineageRepoError::Binding("namespace lineage record"))?
            .record(payload, &self.receipt.source_revision, &mut self.files)
    }

    pub fn begin_membership_page(&mut self) {
        self.files.clear();
        self.artifacts.clear();
        self.timelines.clear();
        self.complete = false;
    }

    pub fn artifact_record(&mut self, record: &Value) -> LineageRepoResult<Vec<u8>> {
        self.complete = false;
        let analysis = self
            .analysis
            .as_mut()
            .ok_or(LineageRepoError::Binding("artifact lineage record set"))?;
        analysis.record(record, &self.receipt.source_revision, &mut self.artifacts)
    }

    pub fn finish(&mut self) -> LineageRepoResult<()> {
        if let Some(namespace) = &self.namespace {
            let Some(TargetCoverage::Namespace(coverage)) = &self.coverage else {
                return Err(LineageRepoError::Binding("namespace lineage coverage"));
            };
            namespace.finish(coverage)?;
        }
        if let Some(analysis) = &self.analysis {
            analysis.finish()?;
        }
        if let Some(timeline) = &self.timeline {
            timeline.finish()?;
        }
        self.complete = true;
        Ok(())
    }

    pub fn requires_artifacts(&self) -> bool {
        self.analysis.is_some()
    }

    pub fn requires_timeline(&self) -> bool {
        self.timeline.is_some()
    }

    pub fn native_member(&self, index: usize) -> LineageRepoResult<(&Value, &[EvidenceRef])> {
        let member = self
            .native_consistency
            .as_ref()
            .and_then(|mapping| mapping.members.get(index))
            .ok_or(LineageRepoError::Binding("native mapping member"))?;
        Ok((&member.payload, &member.inputs))
    }

    pub fn timeline_record(&mut self, record: &Value) -> LineageRepoResult<Vec<u8>> {
        self.complete = false;
        self.timeline
            .as_mut()
            .ok_or(LineageRepoError::Binding("timeline record set"))?
            .record(record, &self.receipt.source_revision, &mut self.timelines)
    }

    fn new(receipt: &SnapshotAnalysisReceipt, payload: &Value) -> LineageRepoResult<Self> {
        receipt
            .validate()
            .map_err(|_| LineageRepoError::Binding("snapshot lineage receipt"))?;
        let digest = hex::encode(Sha256::digest(serde_json::to_vec(payload)?));
        if receipt.output_sha256 != digest {
            return Err(LineageRepoError::Binding("snapshot lineage payload digest"));
        }
        Ok(Self {
            receipt: receipt.clone(),
            native_kind: None,
            analysis_profile: None,
            coverage: None,
            namespace_scope: None,
            files: BTreeSet::new(),
            artifacts: BTreeMap::new(),
            timelines: BTreeMap::new(),
            native_consistency: None,
            namespace: None,
            analysis: None,
            timeline: None,
            complete: true,
        })
    }

    pub(super) fn require_complete(&self) -> LineageRepoResult<()> {
        if !self.complete {
            return Err(LineageRepoError::Binding(
                "incomplete lineage verification materials",
            ));
        }
        Ok(())
    }
}
