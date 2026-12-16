use super::FileRepo;
use domain::{FileEntry, FileEntryId};
use persistence_fjall::{CatalogBrowsePage, CatalogBrowseQuery, CatalogRecordStore};
use persistence_sqlite::{DbError, DbResult};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileSortKey {
    Name,
    Size,
    ModifiedAt,
    Ext,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileSortDirection {
    Asc,
    Desc,
}

impl<M: crate::session::SourceAccessMode> FileRepo<'_, M> {
    pub fn count_entries_visible(
        &self,
        parent_id: Option<&FileEntryId>,
        show_hidden: bool,
    ) -> DbResult<u64> {
        Ok(self
            .indexed_page(
                parent_id,
                0,
                0,
                show_hidden,
                Some((FileSortKey::Name, FileSortDirection::Asc)),
            )?
            .total)
    }

    pub fn find_entries_page_visible_ordered(
        &self,
        parent_id: Option<&FileEntryId>,
        offset: u64,
        limit: u32,
        show_hidden: bool,
        sort: FileSortKey,
        direction: FileSortDirection,
    ) -> DbResult<Vec<FileEntry>> {
        Ok(self
            .indexed_page(
                parent_id,
                offset,
                limit,
                show_hidden,
                Some((sort, direction)),
            )?
            .records
            .into_iter()
            .map(crate::detail::file_entry)
            .collect())
    }

    /// Returns rows and their total from the same native catalog snapshot.
    pub fn find_entries_page_visible_ordered_with_total(
        &self,
        parent_id: Option<&FileEntryId>,
        offset: u64,
        limit: u32,
        show_hidden: bool,
        sort: FileSortKey,
        direction: FileSortDirection,
    ) -> DbResult<(Vec<FileEntry>, u64)> {
        let page = self.indexed_page(
            parent_id,
            offset,
            limit,
            show_hidden,
            Some((sort, direction)),
        )?;
        Ok((
            page.records
                .into_iter()
                .map(crate::detail::file_entry)
                .collect(),
            page.total,
        ))
    }

    pub(super) fn indexed_page(
        &self,
        parent_id: Option<&FileEntryId>,
        offset: u64,
        limit: u32,
        show_hidden: bool,
        order: Option<(FileSortKey, FileSortDirection)>,
    ) -> DbResult<CatalogBrowsePage> {
        persistence_sqlite::ensure_active()?;
        let owner = crate::detail::source_id_raw(self.conn)?
            .ok_or_else(|| DbError::System("source identity is missing".into()))?;
        let store = crate::runtime::require_source_store_from_access_raw(&self.access)?;
        let catalog = CatalogRecordStore::from_source_store((*store).clone());
        let directories_only = order.is_none();
        let (sort, direction) = order.unwrap_or((FileSortKey::Name, FileSortDirection::Asc));
        catalog
            .browse(
                &catalog.read_snapshot(),
                &CatalogBrowseQuery {
                    source: &owner,
                    parent: parent_id.map(|id| id.0.as_str()),
                    directories_only,
                    show_hidden,
                    sort: sort.into(),
                    descending: direction == FileSortDirection::Desc,
                    offset: usize::try_from(offset)
                        .map_err(|_| DbError::System("catalog offset is too large".into()))?,
                    limit: limit as usize,
                },
            )
            .map_err(|error| DbError::System(error.to_string()))
    }
}
