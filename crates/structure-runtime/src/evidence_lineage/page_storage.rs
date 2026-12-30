use std::{num::NonZeroUsize, sync::atomic::AtomicBool};

use persistence_source::analysis_results::SourcePageStorage;
use persistence_source::runtime::SourceStorageHandle;
use persistence_source::store::read_meta_record;
use persistence_source::store::write_meta_records_batch_idempotent;
use persistence_source::store::MetaBatchEntry;
use persistence_source::store::MetaKeySegment;
use persistence_source::store::MetaRecord;
use persistence_source::store::MetaWriteOutcome;
use persistence_source::store::WriteDurability;
use persistence_sqlite::repositories::VerifiedLineagePage;
use serde::Serialize;
use serde_json::value::RawValue;

use super::{
    pages::{LineageBinding, LineageManifest, LineagePageCursor},
    LineagePublicationError, LineagePublicationResult,
};

const PAGE_KIND: &str = "native-lineage-page-blake3-v2";
const MANIFEST_KIND: &str = "native-lineage-manifest-blake3-v2";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct EncodedStoredPage<'a> {
    pub binding_blake3: &'a str,
    pub index: u64,
    pub previous: Option<&'a LineagePageCursor>,
    pub facts: &'a [Box<RawValue>],
}

pub(super) fn header_byte_len(
    binding_blake3: &str,
    index: u64,
    previous: Option<&LineagePageCursor>,
) -> LineagePublicationResult<u64> {
    Ok(serde_json::to_vec(&EncodedStoredPage {
        binding_blake3,
        index,
        previous,
        facts: &[],
    })?
    .len() as u64)
}

pub(super) fn encode_page(
    binding: &LineageBinding,
    page: &EncodedStoredPage<'_>,
) -> LineagePublicationResult<(LineagePageCursor, MetaRecord)> {
    let bytes = serde_json::to_vec(page)?;
    let digest = blake3::hash(&bytes).to_hex().to_string();
    let record = record(binding, PAGE_KIND, &digest, bytes);
    let cursor = LineagePageCursor {
        index: page.index,
        page_blake3: digest,
    };
    Ok((cursor, record))
}

pub(super) fn read_page<Mode>(
    native: &SourceStorageHandle<Mode>,
    manifest: &LineageManifest,
    binding_key: &str,
    cursor: &LineagePageCursor,
    cancel: &AtomicBool,
) -> LineagePublicationResult<VerifiedLineagePage> {
    let lanes = super::record_batch::ComputeLanes::acquire(manifest.page_rows as usize, 0, cancel)?;
    read_page_with_lanes(native, manifest, binding_key, cursor, lanes.lanes())
}

pub(super) fn read_page_with_lanes<Mode>(
    native: &SourceStorageHandle<Mode>,
    manifest: &LineageManifest,
    binding_key: &str,
    cursor: &LineagePageCursor,
    lanes: NonZeroUsize,
) -> LineagePublicationResult<VerifiedLineagePage> {
    Ok(read_at(
        native,
        manifest,
        binding_key,
        cursor.index,
        Some(&cursor.page_blake3),
        lanes,
    )?
    .1)
}

fn read_at<Mode>(
    native: &SourceStorageHandle<Mode>,
    manifest: &LineageManifest,
    binding_key: &str,
    index: u64,
    expected_digest: Option<&str>,
    lanes: NonZeroUsize,
) -> LineagePublicationResult<(LineagePageCursor, VerifiedLineagePage)> {
    let record = read_meta_record(
        native,
        PAGE_KIND,
        &[
            MetaKeySegment::Text(binding_key),
            MetaKeySegment::U64(index),
        ],
    )?
    .ok_or(LineagePublicationError::Binding)?;
    let source = manifest.binding.receipt.generation().source_revision();
    if record.record_kind != PAGE_KIND
        || record.schema_version != 1
        || record.source_id != source.source_id
        || record.revision != source.revision
        || expected_digest.is_some_and(|digest| record.record_id != digest)
    {
        return Err(LineagePublicationError::Binding);
    }
    let cursor = LineagePageCursor {
        index,
        page_blake3: record.record_id,
    };
    let page = VerifiedLineagePage::decode(
        &record.payload,
        &cursor,
        binding_key,
        manifest.page_count,
        manifest.page_rows,
        manifest.page_bytes,
        lanes,
    )?;
    Ok((cursor, page))
}

pub(super) fn write_pages(
    native: &SourcePageStorage,
    binding_key: &str,
    pages: Vec<(u64, MetaRecord)>,
    manifest: Option<&LineageManifest>,
) -> LineagePublicationResult<Option<String>> {
    let entry = |family, index, record| MetaBatchEntry {
        family,
        segments: vec![
            MetaKeySegment::Text(binding_key),
            MetaKeySegment::U64(index),
        ],
        record,
    };
    let mut entries = pages
        .into_iter()
        .map(|(index, record)| entry(PAGE_KIND, index, record))
        .collect::<Vec<_>>();
    let (digest, durability) = if let Some(manifest) = manifest {
        let bytes = serde_json::to_vec(manifest)?;
        let digest = blake3::hash(&bytes).to_hex().to_string();
        let seal = record(&manifest.binding, MANIFEST_KIND, &digest, bytes);
        entries.push(entry(MANIFEST_KIND, 0, seal));
        (Some(digest), WriteDurability::SyncAll)
    } else {
        (None, WriteDurability::Buffered)
    };
    if write_meta_records_batch_idempotent(native.store()?, entries, durability, true)?
        == MetaWriteOutcome::Conflict
    {
        return Err(LineagePublicationError::Binding);
    }
    Ok(digest)
}

pub(super) fn manifest_digest(manifest: &LineageManifest) -> LineagePublicationResult<String> {
    Ok(blake3::hash(&serde_json::to_vec(manifest)?)
        .to_hex()
        .to_string())
}

pub(super) fn read_manifest<Mode>(
    native: &SourceStorageHandle<Mode>,
    expected: &LineageManifest,
    binding_key: &str,
    digest: &str,
) -> LineagePublicationResult<()> {
    let record = read_meta_record(
        native,
        MANIFEST_KIND,
        &[MetaKeySegment::Text(binding_key), MetaKeySegment::U64(0)],
    )?
    .ok_or(LineagePublicationError::Binding)?;
    if record.record_kind != MANIFEST_KIND
        || record.schema_version != 1
        || record.source_id
            != expected
                .binding
                .receipt
                .generation()
                .source_revision()
                .source_id
        || record.revision
            != expected
                .binding
                .receipt
                .generation()
                .source_revision()
                .revision
        || record.record_id != digest
        || blake3::hash(&record.payload).to_hex().as_str() != digest
        || serde_json::from_slice::<LineageManifest>(&record.payload)? != *expected
    {
        return Err(LineagePublicationError::Binding);
    }
    Ok(())
}

pub(super) fn read_index<Mode>(
    native: &SourceStorageHandle<Mode>,
    manifest: &LineageManifest,
    binding_key: &str,
    index: u64,
    cancel: &AtomicBool,
) -> LineagePublicationResult<(LineagePageCursor, VerifiedLineagePage)> {
    let lanes = super::record_batch::ComputeLanes::acquire(manifest.page_rows as usize, 0, cancel)?;
    read_at(native, manifest, binding_key, index, None, lanes.lanes())
}

pub(super) fn binding_digest(binding: &LineageBinding) -> LineagePublicationResult<String> {
    Ok(domain::structure::canonical_blake3(
        "native-lineage-binding-blake3-v1",
        binding,
    )?)
}

fn record(binding: &LineageBinding, kind: &str, digest: &str, bytes: Vec<u8>) -> MetaRecord {
    let source = binding.receipt.generation().source_revision();
    MetaRecord {
        record_kind: kind.to_owned(),
        schema_version: 1,
        record_id: digest.to_owned(),
        source_id: source.source_id.clone(),
        revision: source.revision,
        payload: bytes,
    }
}
