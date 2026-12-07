use std::path::Path;

use domain::structure::{SnapshotAnalysisReceipt, SourceRevisionRef};
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::fjall::{encode_key, KeyPart, KeyspaceName, PersistMode, VersionedEnvelope};
use crate::runtime::{ReadOnlyStorageRuntime, ReadWriteStorageRuntime};

use super::{
    sha256, verify_output, AnalysisResult, AnalysisResultError, AnalysisResultRef, StoredPayload,
    DIRECTORY_NAME, RECORD_KIND,
};

const MANIFEST_KIND: &str = "snapshot_analysis_result_manifest";

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ResultManifest {
    receipt_id: String,
    source_revision: SourceRevisionRef,
    output_sha256: String,
    payload_sha256: String,
}

pub(super) fn write(
    directory: &Path,
    receipt: &SnapshotAnalysisReceipt,
    output: &Value,
) -> Result<AnalysisResultRef, AnalysisResultError> {
    let payload = serde_json::to_vec(&StoredPayload { receipt, output })?;
    let manifest = serde_json::to_vec(&ResultManifest {
        receipt_id: receipt.id.clone(),
        source_revision: receipt.source_revision.clone(),
        output_sha256: receipt.output_sha256.clone(),
        payload_sha256: sha256(&payload),
    })?;
    let digest = sha256(&manifest);
    let entries = [(RECORD_KIND, payload), (MANIFEST_KIND, manifest)]
        .into_iter()
        .map(|(kind, bytes)| {
            Ok((
                key(kind, &receipt.id)?,
                VersionedEnvelope::new(
                    kind,
                    1,
                    &receipt.id,
                    &receipt.source_revision.source_id,
                    receipt.source_revision.revision,
                    bytes,
                ),
            ))
        })
        .collect::<Result<Vec<_>, AnalysisResultError>>()?;
    let runtime = ReadWriteStorageRuntime::open(directory)?;
    runtime
        .source()
        .source_store()
        .write_immutable_envelopes(KeyspaceName::Meta, &entries, PersistMode::SyncAll)
        .map_err(|error| match error {
            crate::fjall::FjallStorageError::ImmutableRecordConflict => {
                AnalysisResultError::ContentConflict
            }
            error => AnalysisResultError::Storage(error),
        })?;
    Ok(reference(receipt, digest))
}

pub(super) fn read(
    directory: &Path,
    source: &SourceRevisionRef,
    receipt_id: &str,
) -> Result<AnalysisResult, AnalysisResultError> {
    let runtime = ReadOnlyStorageRuntime::open(directory)?;
    let store = runtime.source();
    let snapshot = store.snapshot();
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
            || record.schema_version != 1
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
        || metadata.payload_sha256 != sha256(&result.payload)
    {
        return Err(AnalysisResultError::ManifestMismatch);
    }
    Ok(AnalysisResult {
        reference: reference(&receipt, sha256(&manifest.payload)),
        receipt,
        output,
    })
}

fn reference(receipt: &SnapshotAnalysisReceipt, manifest_sha256: String) -> AnalysisResultRef {
    AnalysisResultRef {
        source_id: receipt.source_revision.source_id.clone(),
        receipt_id: receipt.id.clone(),
        output_sha256: receipt.output_sha256.clone(),
        manifest_sha256,
        generation_name: format!("{DIRECTORY_NAME}/{}", receipt.id),
    }
}

fn key(kind: &str, receipt_id: &str) -> Result<Vec<u8>, AnalysisResultError> {
    Ok(encode_key(kind, &[KeyPart::Text(receipt_id.into())])?)
}
