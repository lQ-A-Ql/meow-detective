use super::SEALED_KEYSPACES;
use crate::{
    source_store::ensure_not_cancelled, FileEntryRecord, KeyspaceName, Result, SourceReadSnapshot,
    SourceStore, VersionedEnvelope,
};
use sha2::{Digest, Sha256};
use std::{ops::Bound, sync::atomic::AtomicBool};

const PAGE_ENTRIES: usize = 4_096;
const PAGE_BYTES: u64 = 8 * 1024 * 1024;

pub(super) fn immutable_data_digest(
    source: &SourceStore,
    cancel: &AtomicBool,
    progress: &mut impl FnMut(u64, u64),
) -> Result<String> {
    immutable_database_digest(source.database(), cancel, progress)
}

pub(super) fn immutable_database_digest(
    source: &crate::SourceDatabase,
    cancel: &AtomicBool,
    progress: &mut impl FnMut(u64, u64),
) -> Result<String> {
    digest_with_catalog(source, cancel, progress, None)
}

pub(super) type CatalogVisitor<'a> = dyn FnMut(FileEntryRecord) -> Result<()> + 'a;

pub(super) fn digest_with_catalog(
    source: &crate::SourceDatabase,
    cancel: &AtomicBool,
    progress: &mut impl FnMut(u64, u64),
    mut catalog: Option<&mut CatalogVisitor<'_>>,
) -> Result<String> {
    let profile = tracing::enabled!(target: "meow_import_postprocess", tracing::Level::TRACE);
    let started = profile.then(std::time::Instant::now);
    let snapshot = source.read_snapshot();
    let mut page_read = std::time::Duration::ZERO;
    let mut hash = std::time::Duration::ZERO;
    let mut catalog_visit = std::time::Duration::ZERO;
    let mut hasher = Sha256::new();
    let mut records = 0u64;
    let mut bytes = 0u64;
    let mut page = Vec::with_capacity(PAGE_ENTRIES);
    for keyspace in SEALED_KEYSPACES {
        ensure_not_cancelled(cancel)?;
        let name = keyspace.as_str().as_bytes();
        hasher.update((name.len() as u64).to_be_bytes());
        hasher.update(name);
        let mut entries = digest_entries(&snapshot, keyspace);
        let mut pending = None;
        loop {
            let page_started = profile.then(std::time::Instant::now);
            page.clear();
            let mut page_bytes = 0;
            while page.len() < PAGE_ENTRIES && page_bytes < PAGE_BYTES {
                ensure_not_cancelled(cancel)?;
                let entry = match pending.take() {
                    Some(entry) => entry,
                    None => match entries.next() {
                        Some(entry) => entry.into_inner()?,
                        None => break,
                    },
                };
                let entry_bytes = entry.0.len() as u64 + entry.1.len() as u64;
                if !page.is_empty() && page_bytes + entry_bytes > PAGE_BYTES {
                    pending = Some(entry);
                    break;
                }
                page_bytes += entry_bytes;
                page.push(entry);
            }
            crate::instrumentation::record_scan(page.len(), page_bytes as usize);
            if let Some(start) = page_started {
                page_read += start.elapsed();
            }
            if page.is_empty() {
                break;
            }
            let hash_started = profile.then(std::time::Instant::now);
            for (key, value) in &page {
                hash_entry(&mut hasher, key, value, cancel)?;
            }
            if let Some(start) = hash_started {
                hash += start.elapsed();
            }
            if keyspace == KeyspaceName::CatalogRecords {
                if let Some(visit) = catalog.as_deref_mut() {
                    let visit_started = profile.then(std::time::Instant::now);
                    for (key, value) in &page {
                        ensure_not_cancelled(cancel)?;
                        let record =
                            crate::catalog::decode_record(VersionedEnvelope::decode(value)?)?;
                        if record.record_cursor()?.as_slice() != key.as_ref() {
                            return Err(crate::FjallStorageError::CatalogRecordIdentityMismatch);
                        }
                        visit(record)?;
                    }
                    if let Some(start) = visit_started {
                        catalog_visit += start.elapsed();
                    }
                }
            }
            records += page.len() as u64;
            bytes += page_bytes;
            progress(records, bytes);
            ensure_not_cancelled(cancel)?;
        }
    }
    let digest = hex::encode(hasher.finalize());
    if let Some(start) = started {
        let ns =
            |elapsed: std::time::Duration| u64::try_from(elapsed.as_nanos()).unwrap_or(u64::MAX);
        tracing::trace!(
            target: "meow_import_postprocess",
            stage = "catalogDigest",
            elapsed_ns = ns(start.elapsed()),
            page_read_ns = ns(page_read),
            hash_entries_ns = ns(hash),
            catalog_decode_visit_ns = ns(catalog_visit),
            records,
            bytes,
            "catalog data digest computed"
        );
    }
    Ok(digest)
}

fn digest_entries(snapshot: &SourceReadSnapshot, keyspace: KeyspaceName) -> fjall::Iter {
    // All sealed keyspaces are immutable and belong to the base catalog.
    let mut owner = snapshot;
    while let Some(base) = owner.catalog.as_deref() {
        owner = base;
    }
    owner.snapshot.range::<&[u8], _>(
        &owner.keyspaces[&keyspace],
        (Bound::<&[u8]>::Unbounded, Bound::<&[u8]>::Unbounded),
    )
}

fn hash_entry(hasher: &mut Sha256, key: &[u8], value: &[u8], cancel: &AtomicBool) -> Result<()> {
    hasher.update((key.len() as u64).to_be_bytes());
    hash_bytes(hasher, key, cancel)?;
    hasher.update((value.len() as u64).to_be_bytes());
    hash_bytes(hasher, value, cancel)
}

fn hash_bytes(hasher: &mut Sha256, bytes: &[u8], cancel: &AtomicBool) -> Result<()> {
    for chunk in bytes.chunks(64 * 1024) {
        ensure_not_cancelled(cancel)?;
        hasher.update(chunk);
    }
    Ok(())
}
