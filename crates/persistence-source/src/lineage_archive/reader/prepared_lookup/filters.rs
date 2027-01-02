use super::super::super::history::HistoryKeys;

// Keep the shared negative-filter budget at 16 MiB across all verified slots.
// Uncovered archives always use exact Fjall index queries.
const MAX_WORDS: usize = 16 * 1024 * 1024 / size_of::<u64>();

pub(super) fn reserve_words(count: u64, used: usize) -> Option<usize> {
    let words = count.saturating_mul(40).div_ceil(64).max(1);
    let words = usize::try_from(words).ok()?;
    let remaining = MAX_WORDS.saturating_sub(used);
    (words <= remaining).then_some(words)
}

pub(in crate::lineage_archive) fn reserve(count: u64, used: usize) -> Option<HistoryKeys> {
    reserve_words(count, used).map(HistoryKeys::with_words)
}
