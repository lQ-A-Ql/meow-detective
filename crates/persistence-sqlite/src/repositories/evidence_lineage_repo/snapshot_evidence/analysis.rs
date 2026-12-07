use std::collections::BTreeMap;

use domain::structure::{SnapshotAnalysisReceipt, SourceRevisionRef};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::super::{LineageRepoError, LineageRepoResult};

pub struct AnalysisRecordSetVerifier {
    collection: String,
    source: SourceRevisionRef,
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

pub(super) fn record_bytes(payload: &Value) -> LineageRepoResult<Vec<u8>> {
    Ok(serde_json::to_vec(&serde_json::from_value::<
        ArtifactRecord,
    >(payload.clone())?)?)
}

impl AnalysisRecordSetVerifier {
    pub fn artifacts(
        receipt: &SnapshotAnalysisReceipt,
        payload: &Value,
    ) -> LineageRepoResult<Self> {
        receipt
            .validate()
            .map_err(|_| LineageRepoError::Binding("snapshot lineage receipt"))?;
        if hex::encode(Sha256::digest(serde_json::to_vec(payload)?)) != receipt.output_sha256 {
            return Err(LineageRepoError::Binding("snapshot lineage payload digest"));
        }
        Self::new(receipt, payload, "artifacts")?
            .ok_or(LineageRepoError::Binding("artifact lineage record set"))
    }

    pub fn record_artifact(&mut self, payload: &Value) -> LineageRepoResult<()> {
        let record: ArtifactRecord = serde_json::from_value(payload.clone())?;
        if record.data_source_id != self.source.source_id {
            return Err(LineageRepoError::Binding("analysis record membership"));
        }
        self.push_bytes(&serde_json::to_vec(&record)?)
    }

    pub(super) fn new(
        receipt: &SnapshotAnalysisReceipt,
        payload: &Value,
        collection: &str,
    ) -> LineageRepoResult<Option<Self>> {
        let output: Output = serde_json::from_value(payload.clone())?;
        if output.source_revision != receipt.source_revision {
            return Err(LineageRepoError::Binding("analysis lineage source"));
        }
        let matching = output
            .manifest
            .record_sets
            .iter()
            .filter(|record| record.collection == collection)
            .collect::<Vec<_>>();
        match matching.as_slice() {
            [] => Ok(None),
            [record] => Ok(Some(Self {
                collection: collection.into(),
                source: receipt.source_revision.clone(),
                expected_count: record.record_count,
                expected_digest: record.records_sha256.clone(),
                count: 0,
                digest: Sha256::new(),
            })),
            _ => Err(LineageRepoError::Binding("duplicate analysis record set")),
        }
    }

    pub(super) fn record(
        &mut self,
        payload: &Value,
        source: &SourceRevisionRef,
        records: &mut BTreeMap<String, Option<String>>,
    ) -> LineageRepoResult<()> {
        let (id, source_id, parent, bytes) = if self.collection == "artifacts" {
            let record: ArtifactRecord = serde_json::from_value(payload.clone())?;
            let bytes = serde_json::to_vec(&record)?;
            (
                record.id,
                record.data_source_id,
                record.source_object_id,
                bytes,
            )
        } else {
            let record: domain::TimelineEvent = serde_json::from_value(payload.clone())?;
            let source_id = payload["data_source_id"]
                .as_str()
                .ok_or(LineageRepoError::Binding("timeline source"))?
                .to_owned();
            (
                record.id.0,
                source_id,
                Some(record.source_object_id),
                serde_json::to_vec(payload)?,
            )
        };
        if source_id != source.source_id || records.insert(id, parent).is_some() {
            return Err(LineageRepoError::Binding("analysis record membership"));
        }
        self.push_bytes(&bytes)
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
