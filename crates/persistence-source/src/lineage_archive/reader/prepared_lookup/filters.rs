use super::super::super::history::HistoryKeys;
use super::Index;

// Keep the combined budget for the scratch database and negative filters at
// 64 MiB. Uncovered archives always use the exact location index.
const WORDS: usize = 16 * 1024 * 1024 / size_of::<u64>();

#[derive(Default)]
pub(super) struct SlotFilters {
    used: usize,
    slots: Vec<Option<HistoryKeys>>,
}

impl SlotFilters {
    pub(super) fn reserve(&self, count: u64) -> Option<HistoryKeys> {
        // About 4 indexed reference/subject keys per record, 10 bits per key.
        let words = count.saturating_mul(40).div_ceil(64).max(1);
        let words = usize::try_from(words).ok()?;
        (words <= WORDS - self.used).then(|| HistoryKeys::with_words(words))
    }

    pub(super) fn commit(&mut self, filter: Option<HistoryKeys>) {
        if let Some(keys) = &filter {
            self.used += keys.words();
        }
        self.slots.push(filter);
    }

    pub(super) fn candidates<'a>(
        &self,
        slot: usize,
        index: Index,
        keys: &[&'a str],
    ) -> Vec<&'a str> {
        let filter = self.slots[slot].as_ref();
        keys.iter()
            .copied()
            .filter(|id| filter.is_none_or(|filter| !filter.excludes(index, id)))
            .collect()
    }
}
