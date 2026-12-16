use domain::FileEntry;
use persistence_fjall::{CatalogBrowseQuery, CatalogRecordStore};
use persistence_sqlite::{DbError, DbResult};

use super::{FileRepo, FileSortDirection, FileSortKey};

impl<M: crate::session::SourceAccessMode> FileRepo<'_, M> {
    pub fn find_entry_position(
        &self,
        entry: &FileEntry,
        show_hidden: bool,
        sort: FileSortKey,
        direction: FileSortDirection,
    ) -> DbResult<Option<u64>> {
        persistence_sqlite::read_operation::ensure_active()?;
        let source = crate::detail::source_id_raw(self.conn)?
            .ok_or_else(|| DbError::System("source identity is missing".into()))?;
        let store = crate::runtime::require_source_store_from_access_raw(&self.access)?;
        let catalog = CatalogRecordStore::from_source_store((*store).clone());
        catalog
            .entry_position(
                &catalog.read_snapshot(),
                &CatalogBrowseQuery {
                    source: &source,
                    parent: entry.parent_id.as_ref().map(|id| id.0.as_str()),
                    directories_only: false,
                    show_hidden,
                    sort: sort.into(),
                    descending: direction == FileSortDirection::Desc,
                    offset: 0,
                    limit: 0,
                },
                &entry.id.0,
            )
            .map_err(|error| DbError::System(error.to_string()))
    }
}
