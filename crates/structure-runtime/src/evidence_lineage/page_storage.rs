use persistence_source::{
    analysis_results::SourcePageStorage,
    runtime::SourceStorageHandle,
    store::{
        meta_records::{
            read_meta_record, write_meta_record_idempotent, MetaKeySegment, MetaRecord,
            MetaWriteOutcome,
        },
        WriteDurability,
    },
};
use persistence_sqlite::repositories::evidence_lineage_repo::VerifiedLineagePage;
use serde::Serialize;
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};

use super::{
    pages::{LineageBinding, LineageManifest, LineagePageCursor},
    LineagePublicationError, LineagePublicationResult,
};

const PAGE_KIND: &str = "native-lineage-page-v1";
const MANIFEST_KIND: &str = "native-lineage-manifest-v1";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct EncodedStoredPage<'a> {
    pub binding_sha256: &'a str,
    pub index: u64,
    pub previous: Option<&'a LineagePageCursor>,
    pub facts: &'a [Box<RawValue>],
}

pub(super) fn header_byte_len(
    binding_sha256: &str,
    index: u64,
    previous: Option<&LineagePageCursor>,
) -> LineagePublicationResult<u64> {
    Ok(serde_json::to_vec(&EncodedStoredPage {
        binding_sha256,
        index,
        previous,
        facts: &[],
    })?
    .len() as u64)
}

pub(super) fn write_page(
    native: &SourcePageStorage,
    binding: &LineageBinding,
    page: &EncodedStoredPage<'_>,
) -> LineagePublicationResult<LineagePageCursor> {
    let bytes = serde_json::to_vec(page)?;
    let digest = hex::encode(Sha256::digest(&bytes));
    write_with_binding_key(
        native,
        binding,
        page.binding_sha256,
        PAGE_KIND,
        page.index,
        &digest,
        bytes,
        WriteDurability::Buffered,
    )?;
    Ok(LineagePageCursor {
        index: page.index,
        page_sha256: digest,
    })
}

pub(super) fn read_page<Mode>(
    native: &SourceStorageHandle<Mode>,
    manifest: &LineageManifest,
    cursor: &LineagePageCursor,
) -> LineagePublicationResult<VerifiedLineagePage> {
    Ok(read_at(native, manifest, cursor.index, Some(&cursor.page_sha256))?.1)
}

fn read_at<Mode>(
    native: &SourceStorageHandle<Mode>,
    manifest: &LineageManifest,
    index: u64,
    expected_digest: Option<&str>,
) -> LineagePublicationResult<(LineagePageCursor, VerifiedLineagePage)> {
    let binding_key = binding_digest(&manifest.binding)?;
    let record = read_meta_record(
        native,
        PAGE_KIND,
        &[
            MetaKeySegment::Text(&binding_key),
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
        page_sha256: record.record_id,
    };
    let pool = source_kernel::resource_budget::current_pool();
    let mut permits = Vec::new();
    let available = pool.available();
    for _ in 0..available
        .cpu
        .min(available.workers)
        .min(manifest.page_rows as u64)
    {
        match pool.acquire(
            source_kernel::resource_budget::Resources {
                cpu: 1,
                workers: 1,
                ..Default::default()
            },
            None,
        ) {
            Ok(permit) => permits.push(permit),
            Err(source_kernel::resource_budget::ResourceError::Busy) => break,
            Err(error) => return Err(error.into()),
        }
    }
    let page = VerifiedLineagePage::decode(
        &record.payload,
        &cursor,
        &binding_digest(&manifest.binding)?,
        manifest.page_count,
        manifest.page_rows,
        manifest.page_bytes,
        std::num::NonZeroUsize::new(permits.len().max(1)).expect("one decoding lane"),
    )?;
    Ok((cursor, page))
}

pub(super) fn write_manifest(
    native: &SourcePageStorage,
    manifest: &LineageManifest,
) -> LineagePublicationResult<()> {
    let bytes = serde_json::to_vec(manifest)?;
    let digest = hex::encode(Sha256::digest(&bytes));
    write(
        native,
        &manifest.binding,
        MANIFEST_KIND,
        0,
        &digest,
        bytes,
        WriteDurability::SyncAll,
    )
}

pub(super) fn manifest_digest(manifest: &LineageManifest) -> LineagePublicationResult<String> {
    Ok(hex::encode(Sha256::digest(serde_json::to_vec(manifest)?)))
}

pub(super) fn read_manifest<Mode>(
    native: &SourceStorageHandle<Mode>,
    expected: &LineageManifest,
    digest: &str,
) -> LineagePublicationResult<()> {
    let binding_key = binding_digest(&expected.binding)?;
    let record = read_meta_record(
        native,
        MANIFEST_KIND,
        &[MetaKeySegment::Text(&binding_key), MetaKeySegment::U64(0)],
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
        || hex::encode(Sha256::digest(&record.payload)) != digest
        || serde_json::from_slice::<LineageManifest>(&record.payload)? != *expected
    {
        return Err(LineagePublicationError::Binding);
    }
    Ok(())
}

pub(super) fn read_index<Mode>(
    native: &SourceStorageHandle<Mode>,
    manifest: &LineageManifest,
    index: u64,
) -> LineagePublicationResult<(LineagePageCursor, VerifiedLineagePage)> {
    read_at(native, manifest, index, None)
}

pub(super) fn binding_digest(binding: &LineageBinding) -> LineagePublicationResult<String> {
    Ok(domain::structure::canonical_identity_digest(
        "native-lineage-binding-v1",
        binding,
    )?)
}

fn write(
    native: &SourcePageStorage,
    binding: &LineageBinding,
    kind: &str,
    index: u64,
    digest: &str,
    bytes: Vec<u8>,
    durability: WriteDurability,
) -> LineagePublicationResult<()> {
    let binding_key = binding_digest(binding)?;
    write_with_binding_key(
        native,
        binding,
        &binding_key,
        kind,
        index,
        digest,
        bytes,
        durability,
    )
}

#[allow(clippy::too_many_arguments)]
fn write_with_binding_key(
    native: &SourcePageStorage,
    binding: &LineageBinding,
    binding_key: &str,
    kind: &str,
    index: u64,
    digest: &str,
    bytes: Vec<u8>,
    durability: WriteDurability,
) -> LineagePublicationResult<()> {
    let native = native.store()?;
    let source = binding.receipt.generation().source_revision();
    let record = MetaRecord {
        record_kind: kind.to_owned(),
        schema_version: 1,
        record_id: digest.to_owned(),
        source_id: source.source_id.clone(),
        revision: source.revision,
        payload: bytes,
    };
    let outcome = write_meta_record_idempotent(
        native,
        kind,
        &[
            MetaKeySegment::Text(binding_key),
            MetaKeySegment::U64(index),
        ],
        &record,
        durability,
        true,
    )?;
    if outcome == MetaWriteOutcome::Conflict {
        return Err(LineagePublicationError::Binding);
    }
    Ok(())
}
