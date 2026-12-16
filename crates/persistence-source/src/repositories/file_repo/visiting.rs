use super::FileRepo;
use domain::FileEntry;
use persistence_sqlite::{DbError, DbResult};

impl<M: crate::session::SourceAccessMode> FileRepo<'_, M> {
    pub fn visit_all(
        &self,
        source: Option<&str>,
        mut visit: impl FnMut(FileEntry) -> DbResult<()>,
    ) -> DbResult<()> {
        if let Some(owner) = crate::detail::source_id_raw(self.conn)? {
            let store = crate::runtime::require_source_store_from_access_raw(&self.access)?;
            if source.is_some_and(|source| source != owner) {
                return Err(DbError::System("source catalog owner mismatch".into()));
            }
            let catalog =
                persistence_fjall::CatalogRecordStore::from_source_store((*store).clone());
            let snapshot = catalog.read_snapshot();
            let mut cursor = None;
            loop {
                persistence_sqlite::read_operation::ensure_active()?;
                let page = catalog
                    .list_all(
                        &snapshot,
                        &owner,
                        cursor.as_deref(),
                        persistence_fjall::ScanDirection::Forward,
                        512,
                    )
                    .map_err(|error| DbError::System(error.to_string()))?;
                for record in page.records {
                    if record.data_source_id != owner {
                        return Err(DbError::System("source catalog owner mismatch".into()));
                    }
                    visit(crate::detail::file_entry(record))?;
                }
                cursor = page.next_cursor;
                if cursor.is_none() {
                    return Ok(());
                }
            }
        }
        Err(DbError::System("source identity is missing".into()))
    }

    pub(super) fn native_count(&self, source: Option<&str>) -> DbResult<Option<u64>> {
        let Some(owner) = crate::detail::source_id_raw(self.conn)? else {
            return Ok(None);
        };
        let store = crate::runtime::open_store_from_access_raw(&self.access)?
            .ok_or_else(|| DbError::System("source detail storage is missing".into()))?;
        if source.is_some_and(|source| source != owner) {
            return Err(DbError::System("source catalog owner mismatch".into()));
        }
        let catalog = persistence_fjall::CatalogRecordStore::from_source_store((*store).clone());
        catalog
            .count(&catalog.read_snapshot(), source)
            .map(Some)
            .map_err(|error| DbError::System(error.to_string()))
    }
}
