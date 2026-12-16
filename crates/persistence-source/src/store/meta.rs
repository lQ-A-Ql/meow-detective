//! Domain-scoped metadata markers and cache records inside source storage.
//!
//! Encapsulates `KeyspaceName::Meta` key encoding and `VersionedEnvelope`
//! framing so business crates never construct raw storage keys or envelopes.

use persistence_fjall::{
    decode_timeline_projection_state, encode_key, timeline_projection_state_key, BatchReceiptState,
    FjallStorageError, KeyPart, KeyspaceName, PersistMode, SourceReadSnapshot, SourceStore,
    TimelineProjectionState, VersionedEnvelope,
};
use serde::Serialize;

use crate::runtime::{
    search_marker::{SearchProjectionMarker, SEARCH_PROJECTION_MARKER_SCHEMA_VERSION},
    ReadOnlySourceStorageHandle, ReadWriteSourceStorageHandle, StorageRuntimeError,
};

const LINUX_SUMMARY_CACHE_FAMILY: &str = "linux.summary";
const REPORT_SUMMARY_FAMILY: &str = "report-summary";
const BITLOCKER_CATALOG_FAMILY: &str = "bitlocker-catalog";

pub fn mark_catalog_projection_seeded(
    source: &ReadWriteSourceStorageHandle,
    source_id: &str,
) -> Result<(), StorageRuntimeError> {
    let key = encode_key("projection", &[KeyPart::Text(source_id.to_owned())])
        .map_err(StorageRuntimeError::Source)?;
    let marker = VersionedEnvelope::new(
        "catalog_projection_seeded",
        1,
        format!("projection:{source_id}"),
        source_id,
        1,
        source_id.as_bytes().to_vec(),
    );
    source.write_envelope(KeyspaceName::Meta, key, &marker, PersistMode::SyncAll)?;
    Ok(())
}

pub fn publish_source_projection_complete(
    source: &ReadWriteSourceStorageHandle,
    source_id: &str,
) -> Result<String, StorageRuntimeError> {
    let key = encode_key("projection", &[KeyPart::Text(source_id.to_owned())])
        .map_err(StorageRuntimeError::Source)?;
    let marker = VersionedEnvelope::new(
        "source_projection_complete",
        1,
        format!("projection:{source_id}"),
        source_id,
        1,
        source_id.as_bytes().to_vec(),
    );
    let receipt = source.write_envelope(KeyspaceName::Meta, key, &marker, PersistMode::SyncAll)?;
    Ok(hex::encode(receipt.batch_digest))
}

pub fn ensure_projection_building(
    source: &ReadWriteSourceStorageHandle,
    source_id: &str,
    family: &str,
) -> Result<(), StorageRuntimeError> {
    let building_kind = if family == "projection" {
        "source_projection_building"
    } else {
        "analysis_projection_building"
    };
    let key = encode_key(family, &[KeyPart::Text(source_id.to_owned())])
        .map_err(StorageRuntimeError::Source)?;
    let snapshot = source.snapshot();
    if source
        .read_envelope(&snapshot, KeyspaceName::Meta, &key)?
        .is_some_and(|envelope| {
            envelope.record_kind == building_kind && envelope.source_id == source_id
        })
    {
        return Ok(());
    }
    let marker = VersionedEnvelope::new(
        building_kind,
        1,
        format!("projection:{source_id}"),
        source_id,
        1,
        source_id.as_bytes().to_vec(),
    );
    source.write_envelope(KeyspaceName::Meta, key, &marker, PersistMode::SyncAll)?;
    Ok(())
}

pub fn is_catalog_projection_published(
    source: &ReadWriteSourceStorageHandle,
    source_id: &str,
) -> Result<bool, StorageRuntimeError> {
    let snapshot = source.snapshot();
    let key = encode_key("projection", &[KeyPart::Text(source_id.to_owned())])
        .map_err(StorageRuntimeError::Source)?;
    Ok(source
        .read_envelope(&snapshot, KeyspaceName::Meta, &key)?
        .is_some_and(|envelope| {
            (envelope.record_kind == "source_projection_complete"
                || envelope.record_kind == "catalog_projection_seeded")
                && envelope.source_id == source_id
        }))
}

pub fn publish_search_projection_marker(
    source: &ReadWriteSourceStorageHandle,
    source_id: &str,
    marker: &SearchProjectionMarker,
) -> Result<(), StorageRuntimeError> {
    let envelope = VersionedEnvelope::from_serializable(
        "search_projection_generation",
        SEARCH_PROJECTION_MARKER_SCHEMA_VERSION,
        format!("search:{source_id}"),
        source_id,
        1,
        marker,
    )
    .map_err(StorageRuntimeError::Source)?;
    let key = encode_key("search", &[KeyPart::Text(source_id.to_owned())])
        .map_err(StorageRuntimeError::Source)?;
    source.write_envelope(KeyspaceName::Meta, key, &envelope, PersistMode::SyncAll)?;
    Ok(())
}

pub fn is_timeline_projection_complete(
    store: &SourceStore,
    source_id: &str,
    expected_identity: &str,
) -> Result<bool, FjallStorageError> {
    let key = timeline_projection_state_key(source_id)?;
    let snapshot = store.database().read_snapshot();
    let Some(envelope) = store.read_envelope(&snapshot, KeyspaceName::Meta, &key)? else {
        return Ok(false);
    };
    Ok(
        decode_timeline_projection_state(&envelope)?.is_some_and(|marker| {
            marker.status == TimelineProjectionState::Complete
                && marker.identity == expected_identity
        }),
    )
}

fn bitlocker_catalog_envelope(
    adapter_hint: &str,
    source_id: &str,
    revision: u64,
    payload: Vec<u8>,
) -> VersionedEnvelope {
    VersionedEnvelope::new(
        "bitlocker_catalog_publication",
        1,
        adapter_hint,
        source_id,
        revision,
        payload,
    )
}

pub fn write_bitlocker_catalog_marker<T: Serialize>(
    store: &SourceStore,
    adapter_hint: &str,
    source_id: &str,
    revision: u64,
    record: &T,
) -> Result<String, FjallStorageError> {
    let payload = serde_json::to_vec(record)
        .map_err(|error| FjallStorageError::InvalidEnvelope(error.to_string()))?;
    let key = encode_key(
        BITLOCKER_CATALOG_FAMILY,
        &[KeyPart::Text(adapter_hint.to_owned())],
    )?;
    let envelope = bitlocker_catalog_envelope(adapter_hint, source_id, revision, payload);
    let receipt = store.write_envelope(KeyspaceName::Meta, key, &envelope, PersistMode::SyncAll)?;
    Ok(hex::encode(receipt.batch_digest))
}

pub fn verify_bitlocker_catalog_marker<T: Serialize>(
    native: &ReadOnlySourceStorageHandle,
    adapter_hint: &str,
    source_id: &str,
    revision: u64,
    record: &T,
    digest: &str,
) -> Result<bool, StorageRuntimeError> {
    let payload = serde_json::to_vec(record).map_err(|error| {
        StorageRuntimeError::Source(FjallStorageError::InvalidEnvelope(error.to_string()))
    })?;
    let expected = bitlocker_catalog_envelope(adapter_hint, source_id, revision, payload);
    let key = encode_key(
        BITLOCKER_CATALOG_FAMILY,
        &[KeyPart::Text(adapter_hint.to_owned())],
    )
    .map_err(StorageRuntimeError::Source)?;
    if native.read_envelope(&native.snapshot(), KeyspaceName::Meta, &key)? != Some(expected) {
        return Ok(false);
    }
    let mut bytes = [0u8; 32];
    if hex::decode_to_slice(digest, &mut bytes).is_err() {
        return Ok(false);
    }
    Ok(matches!(
        native.batch_receipt_state(&bytes)?,
        BatchReceiptState::Present { operation_count: 1 }
    ))
}

pub fn linux_summary_static_key(
    schema_version: u32,
    source_id: &str,
    artifact_revision: u64,
    analysis_revision: u64,
) -> Result<Vec<u8>, FjallStorageError> {
    encode_key(
        LINUX_SUMMARY_CACHE_FAMILY,
        &[
            KeyPart::U32(schema_version),
            KeyPart::Text(source_id.to_owned()),
            KeyPart::Text("static".into()),
            KeyPart::U64(artifact_revision),
            KeyPart::U64(analysis_revision),
        ],
    )
}

pub fn linux_summary_page_key(
    schema_version: u32,
    source_id: &str,
    artifact_revision: u64,
    analysis_revision: u64,
    offset: u64,
    limit: u32,
) -> Result<Vec<u8>, FjallStorageError> {
    encode_key(
        LINUX_SUMMARY_CACHE_FAMILY,
        &[
            KeyPart::U32(schema_version),
            KeyPart::Text(source_id.to_owned()),
            KeyPart::Text("page".into()),
            KeyPart::U64(artifact_revision),
            KeyPart::U64(analysis_revision),
            KeyPart::U64(offset),
            KeyPart::U32(limit),
        ],
    )
}

pub fn read_summary_cache_raw(
    store: &persistence_fjall::SourceReadHandle,
    snapshot: &SourceReadSnapshot,
    key: &[u8],
) -> Result<Option<Vec<u8>>, FjallStorageError> {
    store.read_raw(snapshot, KeyspaceName::Meta, key)
}

pub fn write_summary_cache_raw(
    store: &SourceStore,
    key: Vec<u8>,
    value: Vec<u8>,
) -> Result<(), FjallStorageError> {
    store.write_raw(KeyspaceName::Meta, key, value, PersistMode::SyncData)?;
    Ok(())
}

pub fn report_summary_key(source_id: &str) -> Result<Vec<u8>, FjallStorageError> {
    encode_key(
        REPORT_SUMMARY_FAMILY,
        &[KeyPart::Text(source_id.to_owned())],
    )
}

pub fn has_report_summary(store: &SourceStore, source_id: &str) -> Result<bool, FjallStorageError> {
    Ok(store
        .read_envelope(
            &store.database().read_snapshot(),
            KeyspaceName::Meta,
            &report_summary_key(source_id)?,
        )?
        .is_some())
}

pub fn write_report_summary<T: Serialize>(
    store: &SourceStore,
    source_id: &str,
    data: &T,
) -> Result<(), FjallStorageError> {
    let envelope =
        VersionedEnvelope::from_serializable("report_summary", 1, source_id, source_id, 1, data)?;
    store.write_envelope(
        KeyspaceName::Meta,
        report_summary_key(source_id)?,
        &envelope,
        PersistMode::Buffer,
    )?;
    Ok(())
}
