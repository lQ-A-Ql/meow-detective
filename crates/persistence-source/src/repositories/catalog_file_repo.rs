use crate::repositories::file_repo::FileRepo;
use domain::FileEntry;
use persistence_sqlite::DbError;
use persistence_sqlite::DbResult;
use rusqlite::Connection;

pub use crate::detail::{
    assign_partition_index_to_subtree, partition_index, set_partition_index, update_catalog_parent,
    update_catalog_path, upsert_files_with_partition,
};

pub struct CatalogFileRepo<'a, M: crate::session::SourceAccessMode = crate::session::ReadOnly> {
    conn: &'a Connection,
    _mode: std::marker::PhantomData<M>,
}

impl<'a, M: crate::session::SourceAccessMode> CatalogFileRepo<'a, M> {
    pub fn new(access: &'a (impl crate::session::SourceReadAccess<Mode = M> + ?Sized)) -> Self {
        Self::new_raw(crate::session::read_conn(access))
    }

    pub(crate) fn new_raw(conn: &'a Connection) -> Self {
        Self {
            conn,
            _mode: std::marker::PhantomData,
        }
    }

    pub fn insert_batch_with_partition_index(
        &self,
        entries: &[FileEntry],
        partition_index: usize,
    ) -> DbResult<()>
    where
        M: crate::session::SourceWriteMode,
    {
        if entries.is_empty() {
            return Ok(());
        }
        let tx = crate::detail::AtomicWrite::new(self.conn)?;
        CatalogFileRepo::<crate::session::ReadWrite>::new_raw(&tx)
            .insert_batch_with_partition_index_in_transaction(entries, partition_index)?;
        tx.commit()?;
        Ok(())
    }

    pub fn update_root_with(
        &self,
        id: &domain::FileEntryId,
        update: impl FnOnce(&mut FileEntry),
    ) -> DbResult<FileEntry>
    where
        M: crate::session::SourceWriteMode,
    {
        let tx = crate::detail::AtomicWrite::new(self.conn)?;
        let file = FileRepo::<crate::session::ReadWrite>::new_raw(&tx);
        let mut entry = file
            .find_by_id(id)?
            .ok_or_else(|| DbError::System("catalog root is missing".into()))?;
        update(&mut entry);
        file.update_root_metadata(&entry)?;
        tx.commit()?;
        Ok(entry)
    }

    pub fn insert_batch_with_partition_index_in_transaction(
        &self,
        entries: &[FileEntry],
        partition_index: usize,
    ) -> DbResult<()>
    where
        M: crate::session::SourceWriteMode,
    {
        if entries.is_empty() {
            return Ok(());
        }
        if crate::detail::upsert_files_with_partition_raw(self.conn, entries, partition_index)? {
            return Ok(());
        }
        Err(DbError::System("source detail storage is missing".into()))
    }

    pub fn update_root_in_transaction(&self, entry: &FileEntry) -> DbResult<()>
    where
        M: crate::session::SourceWriteMode,
    {
        if crate::detail::open_store_raw(self.conn)?.is_some() {
            return FileRepo::<crate::session::ReadWrite>::new_raw(self.conn)
                .update_root_metadata(entry);
        }
        Err(DbError::System("source detail storage is missing".into()))
    }
}
