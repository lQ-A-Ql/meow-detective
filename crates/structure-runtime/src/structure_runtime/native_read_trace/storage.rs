use std::path::Path;

use domain::structure::{SourceRevisionRef, VerificationReceipt};
use persistence_source::{
    analysis_results::AnalysisResultScope,
    fjall::{encode_key, KeyPart, KeyspaceName, VersionedEnvelope},
    runtime::ReadOnlySourceStorageHandle,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
};
use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{NativeTraceError, Result};

pub(super) const PAGE: &str = "native-read-trace-page-v1";
pub(super) const MANIFEST: &str = "native-read-trace-manifest-v1";
pub(super) const PLAN: &str = "native-read-trace-plan-v1";
pub(super) const EVENT: &str = "native-read-trace-index-v1";

pub(super) fn scope(root: &Path, source: &SourceRevisionRef) -> Result<AnalysisResultScope> {
    let connection = persistence_sqlite::open_existing_case_read_only(&root.join("app.db"))?;
    SourceRevisionRepo::new(&connection).require_current(source)?;
    let sources = DataSourceRepo::new(&connection);
    let id = domain::DataSourceId(source.source_id.clone());
    if sources.case_id(&id)?.0 != source.case_id {
        return Err(NativeTraceError::Binding);
    }
    Ok(match sources.source_kind(&id)? {
        domain::DataSourceKind::Raw | domain::DataSourceKind::E01 => {
            AnalysisResultScope::VerifiedPhysical
        }
        _ => AnalysisResultScope::PublishedGeneration,
    })
}

pub(super) fn digest(bytes: &[u8]) -> String {
    hex::encode(Sha256::digest(bytes))
}

pub(super) fn binding_digest(
    binding: &domain::structure::NativeReadTraceBinding,
) -> Result<String> {
    binding.validate()?;
    Ok(domain::structure::canonical_identity_digest(
        "native-read-trace-binding-v1",
        binding,
    )?)
}

pub(super) fn store_identity(source: &SourceRevisionRef, generation: &str) -> Result<String> {
    Ok(domain::structure::canonical_identity_digest(
        "native-read-trace-storage-v1",
        &(source, generation),
    )?)
}

pub(super) fn key(trace: &str, kind: &str, item: &str) -> Result<Vec<u8>> {
    Ok(encode_key(
        kind,
        &[KeyPart::Text(trace.into()), KeyPart::Text(item.into())],
    )?)
}

pub(super) fn envelope(
    source: &SourceRevisionRef,
    kind: &str,
    value: &impl Serialize,
) -> Result<VersionedEnvelope> {
    let bytes = serde_json::to_vec(value)?;
    Ok(VersionedEnvelope::new(
        kind,
        1,
        digest(&bytes),
        &source.source_id,
        source.revision,
        bytes,
    ))
}

pub(super) fn validate_envelope(
    record: &VersionedEnvelope,
    source: &SourceRevisionRef,
    kind: &str,
    max_bytes: u64,
) -> Result<()> {
    if record.record_kind != kind
        || record.schema_version != 1
        || record.source_id != source.source_id
        || record.revision != source.revision
        || record.payload.len() as u64 > max_bytes
        || record.record_id != digest(&record.payload)
    {
        return Err(NativeTraceError::Binding);
    }
    Ok(())
}

pub(super) fn read(
    store: &ReadOnlySourceStorageHandle,
    receipt: &VerificationReceipt,
    kind: &str,
    item: &str,
    max_bytes: u64,
) -> Result<VersionedEnvelope> {
    let trace = receipt
        .native_trace
        .as_ref()
        .ok_or(NativeTraceError::Binding)?;
    let record = store
        .read_envelope(
            &store.snapshot(),
            KeyspaceName::Meta,
            &key(&trace.trace_id, kind, item)?,
        )?
        .ok_or(NativeTraceError::Binding)?;
    validate_envelope(&record, &receipt.source_revision, kind, max_bytes)?;
    Ok(record)
}
