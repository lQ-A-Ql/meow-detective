use super::{reader, storage_error, Error, Index, Result};
use persistence_fjall::{decode_key, KeyPart, SourceReadSnapshot};
use persistence_sqlite::repositories::LineageArchiveRegistration as Registration;
use std::{collections::hash_map::RandomState, hash::BuildHasher};

pub(super) use self::assertion_store::AssertionHistoryMemo;

mod assertion_store;

const HISTORY_WORDS: usize = 256 * 1024;
const MAX_HISTORY_MEMO_SCOPES: usize = 8;

/// Fixed byte budget reserved for the negative filter in a verified archive
/// history index.
pub const ARCHIVE_HISTORY_FILTER_BYTES: u64 = (HISTORY_WORDS * std::mem::size_of::<u64>()) as u64;

type HistoryScopeKey = (String, u64, String);

#[derive(Clone)]
pub(super) struct HistoryKeys {
    hasher: RandomState,
    entries: Vec<u64>,
}

impl HistoryKeys {
    fn new() -> Self {
        Self::with_words(HISTORY_WORDS)
    }

    pub(super) fn with_words(words: usize) -> Self {
        Self {
            hasher: RandomState::new(),
            entries: vec![0; words],
        }
    }

    pub(super) fn words(&self) -> usize {
        self.entries.len()
    }

    pub(super) fn remember(&mut self, index: Index, id: &str) {
        for bit in self.positions(index, id) {
            self.entries[bit / 64] |= 1 << (bit % 64);
        }
    }

    pub(super) fn excludes(&self, index: Index, id: &str) -> bool {
        self.positions(index, id)
            .into_iter()
            .any(|bit| self.entries[bit / 64] & (1 << (bit % 64)) == 0)
    }

    fn positions(&self, index: Index, id: &str) -> [usize; 4] {
        let start = self.hasher.hash_one((0u8, index, id));
        let step = self.hasher.hash_one((1u8, index, id)) | 1;
        std::array::from_fn(|i| {
            (start.wrapping_add(step.wrapping_mul(i as u64)) as usize) % (self.entries.len() * 64)
        })
    }
}

fn validate_registrations(
    snapshot: &SourceReadSnapshot,
    first: &persistence_sqlite::repositories::ArchiveSeal,
    registrations: &[Registration],
    check: impl Fn() -> Result<()>,
) -> Result<()> {
    for registration in registrations {
        check()?;
        let seal = &registration.seal;
        if (seal.source_id.as_str(), seal.revision, seal.kind.as_str())
            != (
                first.source_id.as_str(),
                first.revision,
                first.kind.as_str(),
            )
        {
            return Err(Error::Conflict("archive history scope"));
        }
        reader::validate_seal(snapshot, seal)?;
    }
    if registrations
        .windows(2)
        .any(|pair| pair[0].sequence >= pair[1].sequence)
    {
        return Err(Error::Conflict("archive history registration order"));
    }
    Ok(())
}

pub(super) fn history_id(
    name: &str,
    scope: &str,
    count: u64,
    key: &[u8],
    value: &[u8],
) -> Result<String> {
    let (decoded_family, parts) = decode_key(key).map_err(storage_error)?;
    let [KeyPart::Bytes(stored_scope), KeyPart::Bytes(id), KeyPart::U64(ordinal)] =
        parts.as_slice()
    else {
        return Err(Error::Conflict("archive history index key"));
    };
    if decoded_family != name
        || stored_scope != scope.as_bytes()
        || *ordinal == 0
        || *ordinal > count
        || value != ordinal.to_be_bytes()
    {
        return Err(Error::Conflict("archive history index key"));
    }
    String::from_utf8(id.clone()).map_err(|_| Error::Conflict("archive history index identity"))
}

#[cfg(test)]
#[path = "../../tests/unit/lineage_archive_history.rs"]
mod tests;
