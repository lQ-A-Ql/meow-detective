use super::{family, merkle, record_key, storage_error, Error, Index, NativeRecord, Result};
use persistence_fjall::{encode_key, KeyPart, KeyspaceName, SourceReadSnapshot};
use persistence_sqlite::repositories::ArchiveSeal;
use sha2::{Digest, Sha256};

fn scan(
    snapshot: &SourceReadSnapshot,
    family: &str,
    scope: &str,
    after: Option<Vec<u8>>,
    mut visit: impl FnMut(&[u8], &[u8]) -> Result<()>,
) -> Result<()> {
    let prefix = encode_key(family, &[KeyPart::Text(scope.to_owned())]).map_err(storage_error)?;
    snapshot.visit_prefix_from(
        KeyspaceName::Meta,
        &prefix,
        after.as_deref(),
        storage_error,
        |key, value| {
            // Keep the former per-entry limit; only page copies and range restarts disappear.
            if key.len().saturating_add(value.len()) > 8 * 1024 * 1024 {
                return Err(Error::Limit("archive scan entry bytes"));
            }
            visit(key, value)
        },
    )
}

pub(super) fn visit_family(
    snapshot: &SourceReadSnapshot,
    family_name: &str,
    scope: &str,
    visit: impl FnMut(&[u8], &[u8]) -> Result<()>,
) -> Result<()> {
    scan(snapshot, family_name, scope, None, visit)
}

/// The committed digest covers auxiliary data as well as all stored proof nodes.
/// Verifying a large archive must never perform one random read per secondary key.
pub(super) fn index_digest(snapshot: &SourceReadSnapshot, scope: &str) -> Result<String> {
    index_digest_checked(snapshot, scope, || Ok(()))
}

pub(super) fn index_digest_checked(
    snapshot: &SourceReadSnapshot,
    scope: &str,
    mut check: impl FnMut() -> Result<()>,
) -> Result<String> {
    index_digest_visit(snapshot, scope, |_, _, _| check())
}

pub(super) fn verify_full_indexes_checked(
    snapshot: &SourceReadSnapshot,
    seal: &ArchiveSeal,
    check: &impl Fn() -> Result<()>,
) -> Result<()> {
    let mut counts = [0u64; 2];
    let digest = index_digest_visit(snapshot, &seal.storage_key, |name, key, value| {
        check()?;
        let slot = if name == family(Index::Head) {
            0
        } else if name == family(Index::Version) {
            1
        } else {
            return Ok(());
        };
        counts[slot] += 1;
        if counts[slot] > seal.count {
            return Err(Error::Conflict("archive history index count"));
        }
        let _ = super::history::history_id(name, &seal.storage_key, seal.count, key, value)?;
        Ok(())
    })?;
    if digest != seal.index_digest || counts != [seal.count; 2] {
        return Err(Error::Conflict("archive indexes"));
    }
    Ok(())
}

pub(super) fn index_digest_visit(
    snapshot: &SourceReadSnapshot,
    scope: &str,
    mut visit: impl FnMut(&str, &[u8], &[u8]) -> Result<()>,
) -> Result<String> {
    let mut digest = Sha256::new();
    digest.update(b"meow.lineage.index.v1\0");
    let fields = [
        Index::Version,
        Index::Head,
        Index::Reference,
        Index::Execution,
        Index::ByAssertion,
        Index::ByInput,
        Index::BySubject,
        Index::AnalysisObject,
    ];
    for name in fields.into_iter().map(family).chain(["lineage.merkle.v1"]) {
        scan(snapshot, name, scope, None, |key, value| {
            visit(name, key, value)?;
            digest.update((key.len() as u64).to_be_bytes());
            digest.update(key);
            digest.update((value.len() as u64).to_be_bytes());
            digest.update(value);
            Ok(())
        })?;
    }
    Ok(hex::encode(digest.finalize()))
}

type RecordVisitor<'a> = dyn FnMut(&NativeRecord) -> Result<()> + 'a;

pub(super) fn records(
    snapshot: &SourceReadSnapshot,
    seal: &ArchiveSeal,
    visit: Option<&mut RecordVisitor<'_>>,
) -> Result<()> {
    verify_records_checked(snapshot, seal, || Ok(()), visit)
}

pub(super) fn verify_records_checked(
    snapshot: &SourceReadSnapshot,
    seal: &ArchiveSeal,
    mut check: impl FnMut() -> Result<()>,
    mut visit: Option<&mut RecordVisitor<'_>>,
) -> Result<()> {
    verify_record_bytes(snapshot, seal, |value| {
        check()?;
        if let Some(visit) = visit.as_mut() {
            visit(&decode_record(seal, value)?)?;
        }
        Ok(())
    })
}

pub(super) fn verify_record_bytes(
    snapshot: &SourceReadSnapshot,
    seal: &ArchiveSeal,
    mut visit: impl FnMut(&[u8]) -> Result<()>,
) -> Result<()> {
    verify_record_bytes_with_ordinal(snapshot, seal, |_, value| visit(value))
}

pub(super) fn verify_record_bytes_with_ordinal(
    snapshot: &SourceReadSnapshot,
    seal: &ArchiveSeal,
    mut visit: impl FnMut(u64, &[u8]) -> Result<()>,
) -> Result<()> {
    let mut tree = merkle::Frontier::default();
    walk_records(snapshot, seal, |ordinal, value| {
        tree.append(merkle::leaf(&seal.manifest, ordinal, value), |_, _, _| {
            Ok(())
        })?;
        visit(ordinal, value)
    })?;
    if hex::encode(tree.finish(|_, _, _| Ok(()))?) != seal.root {
        return Err(Error::Conflict("archive content"));
    }
    Ok(())
}

pub(super) fn decode_record(seal: &ArchiveSeal, value: &[u8]) -> Result<NativeRecord> {
    let record: NativeRecord = serde_json::from_slice(value)?;
    if record.execution.verification().receipt().id() != seal.receipt_id {
        return Err(Error::Conflict("archive execution receipt"));
    }
    Ok(record)
}

pub(super) fn walk_records(
    snapshot: &SourceReadSnapshot,
    seal: &ArchiveSeal,
    mut visit: impl FnMut(u64, &[u8]) -> Result<()>,
) -> Result<()> {
    let scope = &seal.storage_key;
    let seal_key = record_key(scope, 0)?;
    // The ordinal is the final fixed-width field of the encoded record key.
    // Reuse the validated prefix rather than encoding a new key for each row.
    let (record_prefix, _) = seal_key.split_at(seal_key.len() - size_of::<u64>());
    let mut count = 0u64;
    scan(
        snapshot,
        "lineage.record.v1",
        scope,
        // Ordinal zero is the persisted seal, not a fact.
        Some(seal_key.clone()),
        |key, value| {
            let ordinal = count.checked_add(1).ok_or(Error::Limit("archive count"))?;
            if ordinal > seal.count
                || key.strip_prefix(record_prefix) != Some(ordinal.to_be_bytes().as_slice())
            {
                return Err(Error::Conflict("archive record order"));
            }
            visit(ordinal, value)?;
            count = ordinal;
            Ok(())
        },
    )?;
    if count != seal.count {
        return Err(Error::Conflict("archive content"));
    }
    Ok(())
}
