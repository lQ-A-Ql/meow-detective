use std::collections::BTreeSet;

use domain::structure::{
    canonical_identity, NamespaceCoverage, SnapshotAnalysisReceipt, SourceCaptureRef,
    SourceRevisionRef, TargetSelector,
};
use domain::FileEntry;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};

use super::super::{LineageRepoError, LineageRepoResult};
use crate::repositories::structure_namespace_checkpoint_repo::NamespaceCheckpointRecord;

pub(super) struct NamespaceEvidence {
    checkpoint: NamespaceCheckpointRecord,
    records_sha256: String,
    record_count: u64,
    digest: Sha256,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Output {
    capture: SourceCaptureRef,
    target: TargetSelector,
    coverage: NamespaceCoverage,
    checkpoint: NamespaceCheckpointRecord,
    verify_content: bool,
    records_sha256: String,
    records_order: String,
}

impl NamespaceEvidence {
    pub(super) fn new(
        receipt: &SnapshotAnalysisReceipt,
        payload: &Value,
    ) -> LineageRepoResult<(Self, NamespaceCoverage)> {
        let output: Output = serde_json::from_value(payload.clone())?;
        output
            .coverage
            .validate()
            .map_err(|_| LineageRepoError::Binding("namespace coverage"))?;
        let mode = if output.verify_content {
            let ranges = match &output.target {
                TargetSelector::File { range, .. } => range.map(|range| vec![range]),
                _ => None,
            };
            serde_json::json!({"kind":"verify_content","ranges":ranges})
        } else {
            serde_json::json!({"kind":"inventory"})
        };
        let checkpoint_target = canonical_identity(
            "namespace-run-target-v1",
            &(
                &output.capture.source,
                &output.checkpoint.snapshot_id,
                &output.checkpoint.query_sha256,
                &mode,
            ),
        )?;
        if output.capture.source != receipt.source_revision
            || output.records_order != "namespace-receipt-descending-entry-descending-v1"
            || output
                .target
                .identity()
                .map_err(|_| LineageRepoError::Binding("namespace target"))?
                != receipt.target_id
            || output.checkpoint.target_id != checkpoint_target
            || output.checkpoint.attempt_id != receipt.attempt.attempt_id
            || output.checkpoint.owner_id != receipt.attempt.owner
            || output.coverage.manifest.as_ref().is_none_or(|manifest| {
                output.checkpoint.next_page != manifest.page_count
                    || output.checkpoint.verified_objects != manifest.verified_objects
                    || output.checkpoint.output_receipt.as_deref()
                        != Some(manifest.last_receipt_id.as_str())
                    || output.checkpoint.last_page_sha256.as_deref()
                        != Some(manifest.last_page_sha256.as_str())
                    || output.checkpoint.eof != manifest.eof_witness_sha256.is_some()
            })
        {
            return Err(LineageRepoError::Binding("namespace lineage output"));
        }
        Ok((
            Self {
                checkpoint: output.checkpoint,
                records_sha256: output.records_sha256,
                record_count: 0,
                digest: Sha256::new(),
            },
            output.coverage,
        ))
    }

    pub(super) fn record(
        &mut self,
        payload: &Value,
        source: &SourceRevisionRef,
        files: &mut BTreeSet<String>,
    ) -> LineageRepoResult<Vec<u8>> {
        let entry: FileEntry = serde_json::from_value(payload.clone())?;
        if entry.data_source_id.0 != source.source_id || !files.insert(entry.id.0.clone()) {
            return Err(LineageRepoError::Binding(
                "namespace lineage file membership",
            ));
        }
        let bytes = serde_json::to_vec(&entry)?;
        self.digest.update((bytes.len() as u64).to_le_bytes());
        self.digest.update(&bytes);
        self.record_count = self
            .record_count
            .checked_add(1)
            .ok_or(LineageRepoError::Limit("namespace record count"))?;
        Ok(bytes)
    }

    pub(super) fn finish(&self, coverage: &NamespaceCoverage) -> LineageRepoResult<()> {
        if self.checkpoint.verified_objects
            != coverage
                .verified_objects()
                .map_err(|_| LineageRepoError::Binding("namespace object count"))?
            || self.checkpoint.next_ordinal != self.checkpoint.verified_objects
            || self.record_count != self.checkpoint.verified_objects
            || hex::encode(self.digest.clone().finalize()) != self.records_sha256
            || self.checkpoint.eof
                != domain::structure::TargetCoverage::Namespace(coverage.clone())
                    .is_complete()
                    .map_err(|_| LineageRepoError::Binding("namespace EOF"))?
        {
            return Err(LineageRepoError::Binding("namespace lineage checkpoint"));
        }
        Ok(())
    }
}
