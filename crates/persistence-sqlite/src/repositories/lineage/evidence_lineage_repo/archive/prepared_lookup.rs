use super::super::{EvidenceLineageRepo, LineageRepoResult};
use super::{Index, IndexedRecord, Registration};

impl<M: crate::CaseAccessMode> EvidenceLineageRepo<'_, M> {
    pub(super) fn archive_scan(
        &self,
        registration: &Registration,
        index: Index,
        key: &str,
        after: u64,
        limit: usize,
    ) -> LineageRepoResult<Vec<IndexedRecord>> {
        if let Some((_, lookup)) = self.archive_lookup.borrow().as_ref() {
            if let Some(records) =
                lookup.scan(registration, index, key, Some(after), limit, false)?
            {
                return Ok(records);
            }
        }
        self.reader()?.scan(registration, index, key, after, limit)
    }

    pub(super) fn archive_latest_head(
        &self,
        registration: &Registration,
        key: &str,
        changes_only: bool,
    ) -> LineageRepoResult<Option<IndexedRecord>> {
        if let Some((_, lookup)) = self.archive_lookup.borrow().as_ref() {
            let mut before = None;
            loop {
                let Some(mut records) =
                    lookup.scan(registration, Index::Head, key, before, 1, true)?
                else {
                    break;
                };
                let Some(record) = records.pop() else {
                    return Ok(None);
                };
                if !changes_only || record.record.head_changed() {
                    return Ok(Some(record));
                }
                before = Some(record.ordinal);
            }
        }
        self.reader()?.latest_head(registration, key, changes_only)
    }
}
