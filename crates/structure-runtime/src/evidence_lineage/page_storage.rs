use persistence_source::{
    analysis_results::SourcePageStorage,
    fjall::{encode_key, KeyPart, KeyspaceName, PersistMode, VersionedEnvelope, WriteAction},
    runtime::SourceStorageHandle,
};
use persistence_sqlite::repositories::evidence_lineage_repo::VerifiedLineagePage;
use sha2::{Digest, Sha256};

use super::{
    pages::{LineageBinding, LineageManifest, LineagePageCursor, StoredPage},
    LineagePublicationError, LineagePublicationResult,
};

const PAGE_KIND: &str = "native-lineage-page-v1";
const MANIFEST_KIND: &str = "native-lineage-manifest-v1";

pub(super) fn write_page(
    native: &SourcePageStorage,
    binding: &LineageBinding,
    page: &StoredPage,
) -> LineagePublicationResult<LineagePageCursor> {
    let bytes = serde_json::to_vec(page)?;
    let digest = hex::encode(Sha256::digest(&bytes));
    write(
        native,
        binding,
        PAGE_KIND,
        page.index,
        &digest,
        bytes,
        PersistMode::Buffer,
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
    let key = key(&manifest.binding, PAGE_KIND, index)?;
    let record = native
        .read_envelope(&native.snapshot(), KeyspaceName::Meta, &key)?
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
        PersistMode::SyncAll,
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
    let record = native
        .read_envelope(
            &native.snapshot(),
            KeyspaceName::Meta,
            &key(&expected.binding, MANIFEST_KIND, 0)?,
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
    mode: PersistMode,
) -> LineagePublicationResult<()> {
    let native = native.store()?;
    let source = binding.receipt.generation().source_revision();
    let key = key(binding, kind, index)?;
    let envelope =
        VersionedEnvelope::new(kind, 1, digest, &source.source_id, source.revision, bytes);
    if let Some(prior) = native.read_envelope(&native.snapshot(), KeyspaceName::Meta, &key)? {
        if prior != envelope {
            return Err(LineagePublicationError::Binding);
        }
        return Ok(());
    }
    native.source_store().database().write_batch_independent(
        &[WriteAction::Put {
            keyspace: KeyspaceName::Meta,
            key,
            value: envelope.encode()?,
        }],
        mode,
    )?;
    Ok(())
}

fn key(binding: &LineageBinding, kind: &str, index: u64) -> LineagePublicationResult<Vec<u8>> {
    Ok(encode_key(
        kind,
        &[KeyPart::Text(binding_digest(binding)?), KeyPart::U64(index)],
    )?)
}
