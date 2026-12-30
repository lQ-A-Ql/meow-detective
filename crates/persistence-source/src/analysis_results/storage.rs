use domain::structure::{SnapshotAnalysisReceipt, SourceRevisionRef};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use persistence_fjall::{
    encode_key, FjallStorageError, KeyPart, KeyspaceName, PersistMode, SourceStore,
    VersionedEnvelope,
};

use super::{
    verify_output, AnalysisResult, AnalysisResultError, AnalysisResultRef, StoredPayload,
    DIRECTORY_NAME, RECORD_KIND,
};

const MANIFEST_KIND: &str = "snapshot_analysis_result_manifest";
const SCHEMA_VERSION: u16 = 2;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ResultManifest {
    receipt_id: String,
    source_revision: SourceRevisionRef,
    output_sha256: String,
    payload_blake3: String,
}

pub(super) fn write(
    store: &SourceStore,
    receipt: &SnapshotAnalysisReceipt,
    output: &Value,
) -> Result<AnalysisResultRef, AnalysisResultError> {
    let payload = serde_json::to_vec(&StoredPayload { receipt, output })?;
    let manifest = serde_json::to_vec(&ResultManifest {
        receipt_id: receipt.id.clone(),
        source_revision: receipt.source_revision.clone(),
        output_sha256: receipt.output_sha256.clone(),
        payload_blake3: blake3::hash(&payload).to_hex().to_string(),
    })?;
    let digest = blake3::hash(&manifest);
    let entries = [(RECORD_KIND, payload), (MANIFEST_KIND, manifest)]
        .into_iter()
        .map(|(kind, bytes)| {
            Ok((
                key(kind, &receipt.id)?,
                VersionedEnvelope::new(
                    kind,
                    SCHEMA_VERSION,
                    &receipt.id,
                    &receipt.source_revision.source_id,
                    receipt.source_revision.revision,
                    bytes,
                ),
            ))
        })
        .collect::<Result<Vec<_>, AnalysisResultError>>()?;
    store
        .write_immutable_envelopes(KeyspaceName::Meta, &entries, PersistMode::SyncAll)
        .map_err(|error| match error {
            FjallStorageError::ImmutableRecordConflict => AnalysisResultError::ContentConflict,
            error => AnalysisResultError::Storage(error),
        })?;
    Ok(reference(receipt, digest))
}

pub(super) fn read(
    store: &SourceStore,
    source: &SourceRevisionRef,
    receipt_id: &str,
) -> Result<AnalysisResult, AnalysisResultError> {
    let snapshot = store.database().read_snapshot();
    let result = store
        .read_envelope(
            &snapshot,
            KeyspaceName::Meta,
            &key(RECORD_KIND, receipt_id)?,
        )?
        .ok_or(AnalysisResultError::EnvelopeMismatch)?;
    super::read_work::record_payload(result.payload.len());
    let manifest = store
        .read_envelope(
            &snapshot,
            KeyspaceName::Meta,
            &key(MANIFEST_KIND, receipt_id)?,
        )?
        .ok_or(AnalysisResultError::ManifestMismatch)?;
    for (record, kind) in [(&result, RECORD_KIND), (&manifest, MANIFEST_KIND)] {
        if record.record_kind != kind
            || record.schema_version != SCHEMA_VERSION
            || record.record_id != receipt_id
            || record.source_id != source.source_id
            || record.revision != source.revision
        {
            return Err(AnalysisResultError::EnvelopeMismatch);
        }
    }
    let StoredPayload { receipt, output }: StoredPayload = serde_json::from_slice(&result.payload)?;
    receipt.validate()?;
    if receipt.id != receipt_id || receipt.source_revision != *source {
        return Err(AnalysisResultError::EnvelopeMismatch);
    }
    verify_output(&receipt, &output)?;
    let metadata: ResultManifest = serde_json::from_slice(&manifest.payload)?;
    if metadata.receipt_id != receipt.id
        || metadata.source_revision != *source
        || metadata.output_sha256 != receipt.output_sha256
        || metadata.payload_blake3 != blake3::hash(&result.payload).to_hex().as_str()
    {
        return Err(AnalysisResultError::ManifestMismatch);
    }
    Ok(AnalysisResult {
        reference: reference(&receipt, blake3::hash(&manifest.payload)),
        receipt,
        output,
    })
}

fn reference(receipt: &SnapshotAnalysisReceipt, manifest: blake3::Hash) -> AnalysisResultRef {
    AnalysisResultRef {
        source_id: receipt.source_revision.source_id.clone(),
        receipt_id: receipt.id.clone(),
        output_sha256: receipt.output_sha256.clone(),
        manifest_blake3: manifest.to_hex().to_string(),
        generation_name: format!("{DIRECTORY_NAME}/{}", receipt.id),
    }
}

fn key(kind: &str, receipt_id: &str) -> Result<Vec<u8>, AnalysisResultError> {
    Ok(encode_key(kind, &[KeyPart::Text(receipt_id.into())])?)
}
