use domain::FileEntry;
use persistence_sqlite::connection::DbResult;
use rusqlite::Connection;

mod browse;
mod browse_paging;
mod browse_partition;
mod indexing;
mod lookup;
pub(crate) mod mapping;
mod position;
mod registry_hives;
mod sorting;
mod visiting;
mod writes;

pub const MAX_FILE_QUERY_ROWS: usize = 100_000;

pub(super) fn push_bounded<T>(rows: &mut Vec<T>, row: T) -> DbResult<()> {
    if rows.len() >= MAX_FILE_QUERY_ROWS {
        return Err(persistence_sqlite::DbError::System(
            "file catalog query exceeds the bounded row limit".into(),
        ));
    }
    rows.push(row);
    Ok(())
}

pub use super::record_mapping::{file_entry, file_record};
pub use browse_paging::{FileSortDirection, FileSortKey};
pub use sorting::sort_entries;

pub struct FileRepo<'a, M: crate::session::SourceAccessMode = crate::session::ReadOnly> {
    conn: &'a Connection,
    access: crate::session::SourceReadView<'a>,
    _mode: std::marker::PhantomData<M>,
}

impl<'a> FileRepo<'a, crate::session::ReadOnly> {
    pub fn from_read_view(access: crate::session::SourceReadView<'a>) -> Self {
        Self::from_view(access)
    }
}

impl<'a, M: crate::session::SourceAccessMode> FileRepo<'a, M> {
    pub fn new(access: &'a (impl crate::session::SourceReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::from_view(access.read())
    }

    fn from_view(access: crate::session::SourceReadView<'a>) -> Self {
        Self {
            conn: access.into_connection(),
            access,
            _mode: std::marker::PhantomData,
        }
    }

    pub(crate) fn new_raw(conn: &'a Connection) -> Self {
        Self {
            conn,
            access: crate::session::SourceReadRef::new(conn),
            _mode: std::marker::PhantomData,
        }
    }

    pub(super) fn entries_by_parent(&self, parent_id: Option<&str>) -> DbResult<Vec<FileEntry>> {
        let source_id = crate::detail::source_id_raw(self.conn)?.ok_or_else(|| {
            persistence_sqlite::DbError::System("source identity is missing".into())
        })?;
        let store = crate::runtime::require_source_store_from_access_raw(&self.access)?;
        let repository = persistence_fjall::CatalogRecordStore::from_source_store((*store).clone());
        let snapshot = repository.read_snapshot();
        let mut cursor = None;
        let mut entries = Vec::new();
        loop {
            persistence_sqlite::read_operation::ensure_active()?;
            let page = repository
                .list_by_parent(
                    &snapshot,
                    &source_id,
                    parent_id,
                    cursor.as_deref(),
                    persistence_fjall::ScanDirection::Forward,
                    512,
                )
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            entries.extend(page.records.into_iter().map(crate::detail::file_entry));
            if entries.len() > MAX_FILE_QUERY_ROWS {
                return Err(persistence_sqlite::DbError::System(
                    "file catalog query exceeds the bounded row limit".into(),
                ));
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                return Ok(entries);
            }
        }
    }

    pub(super) fn orphan_directories(&self) -> DbResult<Vec<FileEntry>> {
        let source_id = crate::detail::source_id_raw(self.conn)?.ok_or_else(|| {
            persistence_sqlite::DbError::System("source identity is missing".into())
        })?;
        let store = crate::runtime::require_source_store_from_access_raw(&self.access)?;
        let repository = persistence_fjall::CatalogRecordStore::from_source_store((*store).clone());
        let snapshot = repository.read_snapshot();
        let mut cursor = None;
        let mut entries = Vec::new();
        loop {
            persistence_sqlite::read_operation::ensure_active()?;
            let page = repository
                .list_orphan_directories(
                    &snapshot,
                    &source_id,
                    cursor.as_deref(),
                    persistence_fjall::ScanDirection::Forward,
                    512,
                )
                .map_err(|error| persistence_sqlite::DbError::System(error.to_string()))?;
            for record in page.records {
                if let Some(parent) = &record.parent_id {
                    if parent != &record.id
                        && repository
                            .get(&snapshot, &source_id, parent)
                            .map_err(|error| {
                                persistence_sqlite::DbError::System(error.to_string())
                            })?
                            .is_some()
                    {
                        continue;
                    }
                }
                entries.push(crate::detail::file_entry(record));
            }
            if entries.len() > MAX_FILE_QUERY_ROWS {
                return Err(persistence_sqlite::DbError::System(
                    "file catalog query exceeds the bounded row limit".into(),
                ));
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                return Ok(entries);
            }
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/repositories/file_repo.rs"]
mod tests;
