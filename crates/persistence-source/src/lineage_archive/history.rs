use super::{Error, Index, Result};
use std::{collections::hash_map::RandomState, hash::BuildHasher};

// Keep the shared negative-filter budget at 16 MiB across all verified slots.
// Uncovered archives always use exact Fjall index queries.
const FILTER_MAX_WORDS: usize = 16 * 1024 * 1024 / size_of::<u64>();

pub(in crate::lineage_archive) fn reserve_filter(count: u64, used: usize) -> Option<HistoryKeys> {
    let words = count.saturating_mul(40).div_ceil(64).max(1);
    let words = usize::try_from(words).ok()?;
    let remaining = FILTER_MAX_WORDS.saturating_sub(used);
    (words <= remaining).then(|| HistoryKeys::with_words(words))
}

pub(super) struct HistoryKeys {
    hasher: RandomState,
    entries: Vec<u64>,
}

impl HistoryKeys {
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

pub(super) fn cmp_encoded_id(a: &str, b: &str) -> std::cmp::Ordering {
    a.len()
        .cmp(&b.len())
        .then_with(|| a.as_bytes().cmp(b.as_bytes()))
}

pub(super) fn parse_index_entry<'a>(
    prefix: &[u8],
    count: u64,
    key: &'a [u8],
    value: &[u8],
) -> Result<(&'a str, u64)> {
    let rest = key
        .strip_prefix(prefix)
        .ok_or(Error::Conflict("archive history index key"))?;
    if rest.len() < 14 || rest[0] != 0x01 {
        return Err(Error::Conflict("archive history index key"));
    }
    let id_len = u32::from_be_bytes([rest[1], rest[2], rest[3], rest[4]]) as usize;
    let id_end = 5usize
        .checked_add(id_len)
        .ok_or(Error::Conflict("archive history index key"))?;
    if rest.len() != id_end + 9 || rest[id_end] != 0x13 {
        return Err(Error::Conflict("archive history index key"));
    }
    let ord_bytes = &rest[id_end + 1..id_end + 9];
    let ordinal = u64::from_be_bytes(
        ord_bytes
            .try_into()
            .map_err(|_| Error::Conflict("archive history index key"))?,
    );
    if ordinal == 0 || ordinal > count || value != ord_bytes {
        return Err(Error::Conflict("archive history index key"));
    }
    let id = std::str::from_utf8(&rest[5..id_end])
        .map_err(|_| Error::Conflict("archive history index identity"))?;
    Ok((id, ordinal))
}

#[cfg(test)]
#[path = "../../tests/unit/lineage_archive_history.rs"]
mod tests;
