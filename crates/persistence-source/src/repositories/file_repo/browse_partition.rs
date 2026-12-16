use super::FileRepo;
use domain::{DataSourceId, FileEntry, FileEntryId};
use persistence_sqlite::{DbError, DbResult};

impl<M: crate::session::SourceAccessMode> FileRepo<'_, M> {
    pub(super) fn native_partition_path(
        &self,
        source: &DataSourceId,
        partition: usize,
        paths: &[String],
        case_insensitive: bool,
    ) -> DbResult<Option<FileEntry>> {
        let owner = crate::detail::source_id_raw(self.conn)?
            .ok_or_else(|| DbError::System("source identity is missing".into()))?;
        if owner != source.0 {
            return Err(DbError::System("catalog source identity mismatch".into()));
        }
        let store = crate::runtime::require_source_store_from_access_raw(&self.access)?;
        let partition = u32::try_from(partition)
            .map_err(|_| DbError::System("partition index exceeds Fjall range".into()))?;
        let catalog = persistence_fjall::CatalogRecordStore::from_source_store((*store).clone());
        let snapshot = catalog.read_snapshot();
        for path in paths
            .iter()
            .take(if case_insensitive { 1 } else { paths.len() })
        {
            let mut cursor = None;
            loop {
                let page = if case_insensitive {
                    catalog.find_by_partition_path_ci(
                        &snapshot,
                        &source.0,
                        partition,
                        path,
                        cursor.as_deref(),
                        512,
                    )
                } else {
                    catalog.find_by_path(
                        &snapshot,
                        &source.0,
                        path,
                        cursor.as_deref(),
                        persistence_fjall::ScanDirection::Forward,
                        512,
                    )
                }
                .map_err(|error| DbError::System(error.to_string()))?;
                for record in page.records {
                    if !record.deleted
                        && record.partition_index == Some(partition)
                        && (case_insensitive || record.path == *path)
                    {
                        return Ok(Some(crate::detail::file_entry(record)));
                    }
                }
                cursor = page.next_cursor;
                if cursor.is_none() {
                    break;
                }
            }
        }
        Ok(None)
    }
    pub fn find_mount_children_for_partition(
        &self,
        parent: &FileEntryId,
        source: &DataSourceId,
        partition: usize,
    ) -> DbResult<Vec<FileEntry>> {
        let mut entries = self.native_partition_entries(source, Some(parent), partition)?;
        entries.sort_by(|a, b| {
            b.is_directory()
                .cmp(&a.is_directory())
                .then_with(|| {
                    a.name
                        .to_ascii_lowercase()
                        .cmp(&b.name.to_ascii_lowercase())
                })
                .then_with(|| a.id.0.cmp(&b.id.0))
        });
        Ok(entries)
    }

    pub fn find_root_for_partition(
        &self,
        source: &DataSourceId,
        partition: usize,
    ) -> DbResult<Option<FileEntry>> {
        let entries = self.native_partition_entries(source, None, partition)?;
        Ok(entries.into_iter().min_by(|a, b| a.id.0.cmp(&b.id.0)))
    }

    pub fn find_children_page_for_partition(
        &self,
        parent: &FileEntryId,
        source: &DataSourceId,
        partition: usize,
        offset: u64,
        limit: u32,
    ) -> DbResult<Vec<FileEntry>> {
        let mut entries = self.native_partition_entries(source, Some(parent), partition)?;
        entries.sort_by(|a, b| {
            b.is_directory()
                .cmp(&a.is_directory())
                .then_with(|| a.name.cmp(&b.name))
                .then_with(|| a.id.0.cmp(&b.id.0))
        });
        Ok(entries
            .into_iter()
            .skip(offset as usize)
            .take(limit as usize)
            .collect())
    }

    fn native_partition_entries(
        &self,
        source: &DataSourceId,
        parent: Option<&FileEntryId>,
        partition: usize,
    ) -> DbResult<Vec<FileEntry>> {
        let owner = crate::detail::source_id_raw(self.conn)?
            .ok_or_else(|| DbError::System("source identity is missing".into()))?;
        if owner != source.0 {
            return Err(DbError::System("catalog source identity mismatch".into()));
        }
        let store = crate::runtime::require_source_store_from_access_raw(&self.access)?;
        let partition = u32::try_from(partition)
            .map_err(|_| DbError::System("partition index exceeds Fjall range".into()))?;
        let catalog = persistence_fjall::CatalogRecordStore::from_source_store((*store).clone());
        let snapshot = catalog.read_snapshot();
        let mut entries = Vec::new();
        let mut cursor = None;
        loop {
            let page = catalog
                .list_by_parent(
                    &snapshot,
                    &source.0,
                    parent.map(|id| id.0.as_str()),
                    cursor.as_deref(),
                    persistence_fjall::ScanDirection::Forward,
                    512,
                )
                .map_err(|error| DbError::System(error.to_string()))?;
            entries.extend(
                page.records
                    .into_iter()
                    .filter(|record| record.partition_index == Some(partition) && !record.deleted)
                    .map(crate::detail::file_entry),
            );
            if entries.len() > super::MAX_FILE_QUERY_ROWS {
                return Err(DbError::System(
                    "partition catalog query exceeds the bounded row limit".into(),
                ));
            }
            cursor = page.next_cursor;
            if cursor.is_none() {
                return Ok(entries);
            }
        }
    }
}
