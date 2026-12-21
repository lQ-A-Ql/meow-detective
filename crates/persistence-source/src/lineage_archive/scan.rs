use super::{family, merkle, record_key, storage_error, Error, Index, NativeRecord, Result};
use persistence_fjall::{encode_key, KeyPart, KeyspaceName, ScanDirection, SourceReadSnapshot};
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
    let mut cursor = after;
    loop {
        let page = snapshot
            .keyset_bounded(
                KeyspaceName::Meta,
                &prefix,
                cursor.as_deref(),
                ScanDirection::Forward,
                2048,
                8 * 1024 * 1024,
            )
            .map_err(storage_error)?;
        for entry in page.entries {
            visit(&entry.key, &entry.value)?;
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            return Ok(());
        }
    }
}

/// The committed digest covers auxiliary data as well as all stored proof nodes.
/// Verifying a large archive must never perform one random read per secondary key.
pub(super) fn index_digest(snapshot: &SourceReadSnapshot, scope: &str) -> Result<String> {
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
    mut visit: Option<&mut RecordVisitor<'_>>,
) -> Result<()> {
    let scope = &seal.storage_key;
    let mut tree = merkle::Frontier::default();
    scan(
        snapshot,
        "lineage.record.v1",
        scope,
        Some(record_key(scope, 0)?),
        |key, value| {
            let ordinal = tree
                .count
                .checked_add(1)
                .ok_or(Error::Limit("archive count"))?;
            if ordinal > seal.count || key != record_key(scope, ordinal)? {
                return Err(Error::Conflict("archive record order"));
            }
            tree.append(merkle::leaf(&seal.manifest, ordinal, value), |_, _, _| {
                Ok(())
            })?;
            if let Some(visit) = visit.as_mut() {
                let record: NativeRecord = serde_json::from_slice(value)?;
                if record.execution.verification().receipt().id() != seal.receipt_id {
                    return Err(Error::Conflict("archive execution receipt"));
                }
                visit(&record)?;
            }
            Ok(())
        },
    )?;
    if tree.count != seal.count || hex::encode(tree.finish(|_, _, _| Ok(()))?) != seal.root {
        return Err(Error::Conflict("archive content"));
    }
    Ok(())
}
