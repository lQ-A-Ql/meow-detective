use std::collections::BTreeMap;

use domain::structure::{SnapshotAnalysisReceipt, SourceRevisionRef};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::super::{LineageRepoError, LineageRepoResult};

pub struct AnalysisRecordSetVerifier {
    source_id: String,
    expected_count: u64,
    expected_digest: String,
    count: u64,
    digest: Sha256,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Output {
    source_revision: SourceRevisionRef,
    manifest: Manifest,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Manifest {
    record_sets: Vec<RecordSet>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RecordSet {
    collection: String,
    record_count: u64,
    records_sha256: String,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct ArtifactRecord {
    id: String,
    data_source_id: String,
    artifact_type: String,
    source_object_id: Option<String>,
    content_sha256: Option<String>,
    attrs: Value,
}

impl AnalysisRecordSetVerifier {
    pub fn artifacts(
        receipt: &SnapshotAnalysisReceipt,
        payload: &Value,
    ) -> LineageRepoResult<Self> {
        super::verify_payload(receipt, payload)?;
        Self::from_manifest(receipt, payload)?
            .0
            .ok_or(LineageRepoError::Binding("artifact lineage record set"))
    }

    pub fn record_artifact(&mut self, payload: &Value) -> LineageRepoResult<()> {
        self.artifact(payload, None).map(|_| ())
    }

    pub(super) fn from_manifest(
        receipt: &SnapshotAnalysisReceipt,
        payload: &Value,
    ) -> LineageRepoResult<(Option<Self>, Option<Self>)> {
        let output = Output::deserialize(payload)?;
        if output.source_revision != receipt.source_revision {
            return Err(LineageRepoError::Binding("analysis lineage source"));
        }
        let mut artifacts = None;
        let mut timeline = None;
        for record in output.manifest.record_sets {
            let slot = match record.collection.as_str() {
                "artifacts" => &mut artifacts,
                "timeline" => &mut timeline,
                _ => continue,
            };
            if slot.is_some() {
                return Err(LineageRepoError::Binding("duplicate analysis record set"));
            }
            *slot = Some(Self {
                source_id: receipt.source_revision.source_id.clone(),
                expected_count: record.record_count,
                expected_digest: record.records_sha256,
                count: 0,
                digest: Sha256::new(),
            });
        }
        Ok((artifacts, timeline))
    }

    pub(super) fn artifact(
        &mut self,
        payload: &Value,
        records: Option<&mut BTreeMap<String, Option<String>>>,
    ) -> LineageRepoResult<Vec<u8>> {
        let record = ArtifactRecord::deserialize(payload)?;
        if record.data_source_id != self.source_id {
            return Err(LineageRepoError::Binding("analysis record membership"));
        }
        let bytes = serde_json::to_vec(&record)?;
        if records.is_some_and(|rows| rows.insert(record.id, record.source_object_id).is_some()) {
            return Err(LineageRepoError::Binding("analysis record membership"));
        }
        self.push_bytes(&bytes)?;
        Ok(bytes)
    }

    pub(super) fn timeline(
        &mut self,
        payload: &Value,
        records: &mut BTreeMap<String, Option<String>>,
    ) -> LineageRepoResult<Vec<u8>> {
        let record = domain::TimelineEvent::deserialize(payload)?;
        let source_id = payload["data_source_id"]
            .as_str()
            .ok_or(LineageRepoError::Binding("timeline source"))?;
        if source_id != self.source_id
            || records
                .insert(record.id.0, Some(record.source_object_id))
                .is_some()
        {
            return Err(LineageRepoError::Binding("analysis record membership"));
        }
        let bytes = serde_json::to_vec(payload)?;
        self.push_bytes(&bytes)?;
        Ok(bytes)
    }

    fn push_bytes(&mut self, bytes: &[u8]) -> LineageRepoResult<()> {
        self.digest.update((bytes.len() as u64).to_le_bytes());
        self.digest.update(bytes);
        self.count = self
            .count
            .checked_add(1)
            .ok_or(LineageRepoError::Limit("analysis record count"))?;
        Ok(())
    }

    pub fn finish(&self) -> LineageRepoResult<()> {
        if self.count != self.expected_count
            || hex::encode(self.digest.clone().finalize()) != self.expected_digest
        {
            return Err(LineageRepoError::Binding(
                "analysis lineage record-set digest",
            ));
        }
        Ok(())
    }
}
