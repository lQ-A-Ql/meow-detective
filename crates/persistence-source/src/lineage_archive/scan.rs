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

const YIELD_CHECK_ROWS: usize = 32;
const YIELD_CHECK_BYTES: usize = 256 * 1024;

pub(super) fn scan_until(
    snapshot: &SourceReadSnapshot,
    family: &str,
    scope: &str,
    after: &mut Option<Vec<u8>>,
    until: Option<Instant>,
    mut visit: impl FnMut(&[u8], &[u8]) -> Result<()>,
) -> Result<bool> {
    let prefix = encode_key(family, &[KeyPart::Text(scope.to_owned())]).map_err(storage_error)?;
    let mut rows = 0usize;
    let mut bytes = 0usize;
    let outcome = snapshot.visit_prefix_from(
        KeyspaceName::Meta,
        &prefix,
        after.as_deref(),
        |error| Stop::Failed(storage_error(error)),
        |key, value| {
            let entry_bytes = key.len().saturating_add(value.len());
            if entry_bytes > 8 * 1024 * 1024 {
                return Err(Stop::Failed(Error::Limit("archive scan entry bytes")));
            }
            visit(key, value).map_err(Stop::Failed)?;
            rows += 1;
            bytes = bytes.saturating_add(entry_bytes);
            if rows >= YIELD_CHECK_ROWS || bytes >= YIELD_CHECK_BYTES {
                rows = 0;
                bytes = 0;
                if until.is_some_and(|end| Instant::now() >= end) {
                    return Err(Stop::Yield(key.to_vec()));
                }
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
    scanned_families: u64,
    logical_bytes: u64,
}

impl IndexVerification {
    pub(super) fn take_stats(&self) -> (u64, u64) {
        (self.scanned_families, self.logical_bytes)
    }

    pub(super) fn advance(
        &mut self,
        snapshot: &SourceReadSnapshot,
        seal: &ArchiveSeal,
        until: Option<Instant>,
        check: &impl Fn() -> Result<()>,
    ) -> Result<bool> {
        let Some(digest) =
            self.advance_digest(snapshot, &seal.storage_key, seal.count, until, check)?
        else {
            return Ok(false);
        };
        if digest != seal.index_digest {
            return Err(Error::Conflict("archive indexes"));
        }
        Ok(true)
    }

    pub(super) fn advance_digest(
        &mut self,
        snapshot: &SourceReadSnapshot,
        scope: &str,
        count: u64,
        until: Option<Instant>,
        check: &impl Fn() -> Result<()>,
    ) -> Result<Option<String>> {
        self.advance_digest_with(snapshot, scope, count, until, check, |_, _, _| Ok(()))
    }

    pub(super) fn advance_digest_with(
        &mut self,
        snapshot: &SourceReadSnapshot,
        scope: &str,
        count: u64,
        until: Option<Instant>,
        check: &impl Fn() -> Result<()>,
        mut on_entry: impl FnMut(Index, &str, u64) -> Result<()>,
    ) -> Result<Option<String>> {
        let scan = self.scan.get_or_insert_with(IndexScan::new);
        let done =
            scan.advance_with_prefix(snapshot, scope, until, |index, prefix, key, value| {
                check()?;
                let Some(index) = index else {
                    return Ok(());
                };
                let (id, ordinal) = super::history::parse_index_entry(prefix, count, key, value)?;
                if index == Index::Head || index == Index::Version {
                    let slot = usize::from(index == Index::Version);
                    self.counts[slot] = self.counts[slot]
                        .checked_add(1)
                        .ok_or(Error::Conflict("archive history index count"))?;
                    if self.counts[slot] > count {
                        return Err(Error::Conflict("archive history index count"));
                    }
                }
                on_entry(index, id, ordinal)?;
                Ok(())
            })?;
        if !done {
            return Ok(None);
        }
        if self.counts != [count; 2] {
            return Err(Error::Conflict("archive indexes"));
        }
        let scan = self.scan.take().expect("verified indexes");
        self.scanned_families = scan.scanned_families;
        self.logical_bytes = scan.logical_bytes;
        Ok(Some(scan.finish()))
    }
}

/// The committed digest covers auxiliary data and all stored proof nodes.
pub(super) struct IndexScan {
    digest: Sha256,
    family: usize,
    after: Option<Vec<u8>>,
    cached_prefix: Option<(usize, Vec<u8>)>,
    pub(super) scanned_families: u64,
    pub(super) logical_bytes: u64,
}

impl IndexScan {
    pub(super) fn new() -> Self {
        Self {
            digest: Sha256::new().chain_update(b"meow.lineage.index.v1\0"),
            family: 0,
            after: None,
            cached_prefix: None,
            scanned_families: 0,
            logical_bytes: 0,
        }
    }

    pub(super) fn advance_with_prefix(
        &mut self,
        snapshot: &SourceReadSnapshot,
        scope: &str,
        until: Option<Instant>,
        mut visit: impl FnMut(Option<Index>, &[u8], &[u8], &[u8]) -> Result<()>,
    ) -> Result<bool> {
        while self.family <= INDEX_ORDER.len() {
            let index = INDEX_ORDER.get(self.family).copied();
            let name = index.map_or("lineage.merkle.v1", family);
            if self
                .cached_prefix
                .as_ref()
                .is_none_or(|(fam, _)| *fam != self.family)
            {
                let prefix =
                    encode_key(name, &[KeyPart::Text(scope.to_owned())]).map_err(storage_error)?;
                self.cached_prefix = Some((self.family, prefix));
            }
            let prefix = &self.cached_prefix.as_ref().expect("cached prefix").1;
            let done =
                scan_prefix_until(snapshot, prefix, &mut self.after, until, |key, value| {
                    visit(index, prefix, key, value)?;
                    self.digest.update((key.len() as u64).to_be_bytes());
                    self.digest.update(key);
                    self.digest.update((value.len() as u64).to_be_bytes());
                    self.digest.update(value);
                    self.logical_bytes = self
                        .logical_bytes
                        .saturating_add((key.len() + value.len()) as u64);
                    Ok(())
                })?;
            if !done {
                return Ok(false);
            }
            self.scanned_families += 1;
            self.family += 1;
            self.cached_prefix = None;
        }
        Ok(true)
    }

    pub(super) fn finish(self) -> String {
        hex::encode(self.digest.finalize())
    }
}

pub(super) fn scan_prefix_until(
    snapshot: &SourceReadSnapshot,
    prefix: &[u8],
    after: &mut Option<Vec<u8>>,
    until: Option<Instant>,
    mut visit: impl FnMut(&[u8], &[u8]) -> Result<()>,
) -> Result<bool> {
    let mut rows = 0usize;
    let mut bytes = 0usize;
    let outcome = snapshot.visit_prefix_from(
        KeyspaceName::Meta,
        prefix,
        after.as_deref(),
        |error| Stop::Failed(storage_error(error)),
        |key, value| {
            let entry_bytes = key.len().saturating_add(value.len());
            if entry_bytes > 8 * 1024 * 1024 {
                return Err(Stop::Failed(Error::Limit("archive scan entry bytes")));
            }
            visit(key, value).map_err(Stop::Failed)?;
            rows += 1;
            bytes = bytes.saturating_add(entry_bytes);
            if rows >= YIELD_CHECK_ROWS || bytes >= YIELD_CHECK_BYTES {
                rows = 0;
                bytes = 0;
                if until.is_some_and(|end| Instant::now() >= end) {
                    return Err(Stop::Yield(key.to_vec()));
                }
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
