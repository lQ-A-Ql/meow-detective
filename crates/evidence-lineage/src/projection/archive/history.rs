use std::collections::HashMap;

use persistence_sqlite::repositories::{
    HistoricalAssertion, HistoricalAssertionLookup, LineageArchiveIndex as Index, LineageRepoError,
    LineageRepoResult, VerifiedLineagePage,
};

const CHUNK_ROWS: usize = 4_096;
const CHUNK_BYTES: usize = 8 * 1024 * 1024;

#[derive(Default)]
pub(super) struct HistoryBatch {
    heads: HashMap<String, HistoricalAssertion>,
    versions: HashMap<String, HistoricalAssertion>,
    pub(super) start: usize,
}

impl HistoryBatch {
    pub(super) fn prepare(
        page: &VerifiedLineagePage,
        remaining: usize,
        history: Option<&dyn HistoricalAssertionLookup>,
    ) -> LineageRepoResult<Self> {
        let mut bytes = 0;
        let mut start = remaining;
        for position in (remaining.saturating_sub(CHUNK_ROWS)..remaining).rev() {
            let size = page
                .fact_byte_len(position)
                .ok_or(LineageRepoError::Binding("archive fact position"))?;
            if start != remaining && bytes + size > CHUNK_BYTES {
                break;
            }
            start = position;
            bytes += size;
        }
        let Some(history) = history else {
            return Ok(Self {
                start,
                ..Self::default()
            });
        };
        // Page zero starts with the independently published summary.
        let first = start.max(usize::from(page.page().index == 0));
        let facts = &page.page().facts[first..remaining];
        let logical: Vec<_> = facts
            .iter()
            .map(|fact| fact.version.identity().logical_key())
            .collect();
        let heads = history.lookup_many(Index::Head, &logical)?;
        let mut versions = HashMap::new();
        let mut missing = Vec::new();
        for fact in facts {
            let id = fact.version.identity();
            if let Some(hit) = heads
                .get(id.logical_key())
                .filter(|head| head.identity.version_id() == id.version_id())
            {
                // A later record in this batch can change the private head.
                versions.insert(id.version_id().to_owned(), hit.clone());
            } else {
                missing.push(id.version_id());
            }
        }
        versions.extend(history.lookup_many(Index::Version, &missing)?);
        Ok(Self {
            heads,
            versions,
            start,
        })
    }

    pub(super) fn get(
        &self,
        index: Index,
        key: &str,
    ) -> LineageRepoResult<Option<HistoricalAssertion>> {
        match index {
            Index::Head => Ok(self.heads.get(key).cloned()),
            Index::Version => Ok(self.versions.get(key).cloned()),
            _ => Err(LineageRepoError::Invalid("archive history index")),
        }
    }
}
