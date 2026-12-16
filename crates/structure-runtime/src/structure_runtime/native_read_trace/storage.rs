use std::path::Path;

use domain::structure::{SourceRevisionRef, VerificationReceipt};
use persistence_source::analysis_results::AnalysisResultScope;
use persistence_source::runtime::SourceStorageHandle;
use persistence_source::store::read_meta_record;
use persistence_source::store::MetaKeySegment;
use persistence_source::store::MetaRecord;
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::SourceRevisionRepo;

use serde::Serialize;
use sha2::{Digest, Sha256};

use super::{NativeTraceError, Result};

pub(super) const PAGE: &str = "native-read-trace-page-v1";
pub(super) const MANIFEST: &str = "native-read-trace-manifest-v1";
pub(super) const PLAN: &str = "native-read-trace-plan-v1";
pub(super) const EVENT: &str = "native-read-trace-index-v1";

pub(super) fn scope(root: &Path, source: &SourceRevisionRef) -> Result<AnalysisResultScope> {
    let connection = persistence_sqlite::CaseReadSession::open(&root.join("app.db"))?;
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

pub(super) fn envelope(
    source: &SourceRevisionRef,
    kind: &str,
    value: &impl Serialize,
) -> Result<MetaRecord> {
    let bytes = serde_json::to_vec(value)?;
    Ok(MetaRecord {
        record_kind: kind.to_owned(),
        schema_version: 1,
        record_id: digest(&bytes),
        source_id: source.source_id.clone(),
        revision: source.revision,
        payload: bytes,
    })
}

pub(super) fn validate_envelope(
    record: &MetaRecord,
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

pub(super) fn read<Mode>(
    store: &SourceStorageHandle<Mode>,
    receipt: &VerificationReceipt,
    kind: &str,
    item: &str,
    max_bytes: u64,
) -> Result<MetaRecord> {
    let trace = receipt
        .native_trace
        .as_ref()
        .ok_or(NativeTraceError::Binding)?;
    let record = read_meta_record(
        store,
        kind,
        &[
            MetaKeySegment::Text(&trace.trace_id),
            MetaKeySegment::Text(item),
        ],
    )?
    .ok_or(NativeTraceError::Binding)?;
    validate_envelope(&record, &receipt.source_revision, kind, max_bytes)?;
    Ok(record)
}
