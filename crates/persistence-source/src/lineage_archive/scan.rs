use super::{family, merkle, record_key, storage_error, Error, Index, NativeRecord, Result};
use persistence_fjall::{encode_key, KeyPart, KeyspaceName, SourceReadSnapshot};
use persistence_sqlite::repositories::ArchiveSeal;
use sha2::{Digest, Sha256};
use std::time::Instant;

const INDEX_ORDER: [Index; 8] = [
    Index::Version,
    Index::Head,
    Index::Reference,
    Index::Execution,
    Index::ByAssertion,
    Index::ByInput,
    Index::BySubject,
    Index::AnalysisObject,
];

enum Stop {
    Yield(Vec<u8>),
    Failed(Error),
}

pub(super) fn scan_until(
    snapshot: &SourceReadSnapshot,
    family: &str,
    scope: &str,
    after: &mut Option<Vec<u8>>,
    until: Option<Instant>,
    mut visit: impl FnMut(&[u8], &[u8]) -> Result<()>,
) -> Result<bool> {
    let prefix = encode_key(family, &[KeyPart::Text(scope.to_owned())]).map_err(storage_error)?;
    let mut rows = 0;
    let outcome = snapshot.visit_prefix_from(
        KeyspaceName::Meta,
        &prefix,
        after.as_deref(),
        |error| Stop::Failed(storage_error(error)),
        |key, value| {
            if key.len().saturating_add(value.len()) > 8 * 1024 * 1024 {
                return Err(Stop::Failed(Error::Limit("archive scan entry bytes")));
            }
            visit(key, value).map_err(Stop::Failed)?;
            rows += 1;
            if rows % 32 == 0 && until.is_some_and(|end| Instant::now() >= end) {
                return Err(Stop::Yield(key.to_vec()));
            }
            Ok(())
        },
    );
    match outcome {
        Ok(()) => {
            *after = None;
            Ok(true)
        }
        Err(Stop::Yield(key)) => {
            *after = Some(key);
            Ok(false)
        }
        Err(Stop::Failed(error)) => Err(error),
    }
}

pub(super) fn visit_family(
    snapshot: &SourceReadSnapshot,
    family_name: &str,
    scope: &str,
    visit: impl FnMut(&[u8], &[u8]) -> Result<()>,
) -> Result<()> {
    scan_until(snapshot, family_name, scope, &mut None, None, visit)?;
    Ok(())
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
    IndexVerification::default().advance(snapshot, seal, None, check)?;
    Ok(())
}

#[derive(Default)]
pub(super) struct IndexVerification {
    scan: Option<IndexScan>,
    counts: [u64; 2],
}

impl IndexVerification {
    pub(super) fn advance(
        &mut self,
        snapshot: &SourceReadSnapshot,
        seal: &ArchiveSeal,
        until: Option<Instant>,
        check: &impl Fn() -> Result<()>,
    ) -> Result<bool> {
        let scan = self.scan.get_or_insert_with(IndexScan::new);
        let done = scan.advance(snapshot, &seal.storage_key, until, |name, key, value| {
            check()?;
            let slot = if name == family(Index::Head) {
                0
            } else if name == family(Index::Version) {
                1
            } else {
                return Ok(());
            };
            self.counts[slot] += 1;
            if self.counts[slot] > seal.count {
                return Err(Error::Conflict("archive history index count"));
            }
            super::history::history_id(name, &seal.storage_key, seal.count, key, value)?;
            Ok(())
        })?;
        if done {
            let digest = self
                .scan
                .take()
                .expect("completed index verification")
                .finish();
            if digest != seal.index_digest || self.counts != [seal.count; 2] {
                return Err(Error::Conflict("archive indexes"));
            }
        }
        Ok(done)
    }
}

pub(super) fn index_digest_visit(
    snapshot: &SourceReadSnapshot,
    scope: &str,
    visit: impl FnMut(&str, &[u8], &[u8]) -> Result<()>,
) -> Result<String> {
    let mut progress = IndexScan::new();
    progress.advance(snapshot, scope, None, visit)?;
    Ok(progress.finish())
}

pub(super) struct IndexScan {
    digest: Sha256,
    family: usize,
    after: Option<Vec<u8>>,
}

impl IndexScan {
    pub(super) fn new() -> Self {
        Self {
            digest: Sha256::new().chain_update(b"meow.lineage.index.v1\0"),
            family: 0,
            after: None,
        }
    }

    pub(super) fn advance(
        &mut self,
        snapshot: &SourceReadSnapshot,
        scope: &str,
        until: Option<Instant>,
        mut visit: impl FnMut(&str, &[u8], &[u8]) -> Result<()>,
    ) -> Result<bool> {
        while self.family <= INDEX_ORDER.len() {
            let name = INDEX_ORDER
                .get(self.family)
                .copied()
                .map_or("lineage.merkle.v1", family);
            let done = scan_until(
                snapshot,
                name,
                scope,
                &mut self.after,
                until,
                |key, value| {
                    visit(name, key, value)?;
                    self.digest.update((key.len() as u64).to_be_bytes());
                    self.digest.update(key);
                    self.digest.update((value.len() as u64).to_be_bytes());
                    self.digest.update(value);
                    Ok(())
                },
            )?;
            if !done {
                return Ok(false);
            }
            self.family += 1;
        }
        Ok(true)
    }

    pub(super) fn finish(self) -> String {
        hex::encode(self.digest.finalize())
    }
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
    visit: impl FnMut(u64, &[u8]) -> Result<()>,
) -> Result<()> {
    RecordScan::default().advance(snapshot, seal, None, visit)?;
    Ok(())
}

#[derive(Default)]
pub(super) struct RecordScan {
    tree: merkle::Frontier,
}

impl RecordScan {
    pub(super) fn advance(
        &mut self,
        snapshot: &SourceReadSnapshot,
        seal: &ArchiveSeal,
        until: Option<Instant>,
        mut visit: impl FnMut(u64, &[u8]) -> Result<()>,
    ) -> Result<bool> {
        let done = walk_from(snapshot, seal, self.tree.count, until, |ordinal, value| {
            self.tree
                .append(merkle::leaf(&seal.manifest, ordinal, value), |_, _, _| {
                    Ok(())
                })?;
            visit(ordinal, value)
        })?;
        if done && hex::encode(self.tree.finish(|_, _, _| Ok(()))?) != seal.root {
            return Err(Error::Conflict("archive content"));
        }
        Ok(done)
    }
}

pub(super) fn decode_record(seal: &ArchiveSeal, value: &[u8]) -> Result<NativeRecord> {
    let record: NativeRecord = serde_json::from_slice(value)?;
    if record.execution.verification().receipt().id() != seal.receipt_id {
        return Err(Error::Conflict("archive execution receipt"));
    }
    Ok(record)
}

pub(super) fn walk_from(
    snapshot: &SourceReadSnapshot,
    seal: &ArchiveSeal,
    mut count: u64,
    until: Option<Instant>,
    mut visit: impl FnMut(u64, &[u8]) -> Result<()>,
) -> Result<bool> {
    let scope = &seal.storage_key;
    let seal_key = record_key(scope, count)?;
    // The ordinal is the final fixed-width field of the encoded record key.
    // Reuse the validated prefix rather than encoding a new key for each row.
    let (record_prefix, _) = seal_key.split_at(seal_key.len() - size_of::<u64>());
    let done = scan_until(
        snapshot,
        "lineage.record.v1",
        scope,
        &mut Some(seal_key.clone()),
        until,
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
    if done && count != seal.count {
        return Err(Error::Conflict("archive content"));
    }
    Ok(done)
}
