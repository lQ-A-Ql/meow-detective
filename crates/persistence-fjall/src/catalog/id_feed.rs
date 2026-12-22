use super::{record_key, CatalogPage, CatalogRecordStore};
use crate::{Result, ScanDirection, SourceReadSnapshot};

impl<S: crate::read_capability::SourceRecordRead> CatalogRecordStore<S> {
    pub fn list_by_id(
        &self,
        snapshot: &SourceReadSnapshot,
        source: &str,
        after: Option<&str>,
        limit: usize,
    ) -> Result<CatalogPage> {
        let cursor = after.map(|id| record_key(source, id)).transpose()?;
        self.list_all(
            snapshot,
            source,
            cursor.as_deref(),
            ScanDirection::Forward,
            limit,
        )
    }
}
