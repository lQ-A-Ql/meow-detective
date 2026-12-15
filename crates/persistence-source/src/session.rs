use crate::{
    control::{generation, identity, opening},
    runtime,
};
use domain::DataSourceId;
use persistence_fjall::{SourceReadHandle, SourceStore};
use persistence_sqlite::{
    migrations::runner,
    repositories::datasource_repo::{DataSourceRepo, DataSourceStorage},
    CaseReadAccess, DbError, DbResult,
};
use rusqlite::{Connection, Transaction, TransactionBehavior};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

mod sealed {
    use rusqlite::Connection;

    pub struct AccessKey;

    pub trait ReadConn {
        fn raw_conn(&self, _key: AccessKey) -> &Connection;
    }

    pub trait WriteConn: ReadConn {}

    impl<T: ReadConn + ?Sized> ReadConn for &T {
        fn raw_conn(&self, _key: AccessKey) -> &Connection {
            (**self).raw_conn(_key)
        }
    }

    impl<T: ReadConn + ?Sized> ReadConn for &mut T {
        fn raw_conn(&self, _key: AccessKey) -> &Connection {
            (**self).raw_conn(_key)
        }
    }

    impl<T: WriteConn + ?Sized> WriteConn for &T {}
    impl<T: WriteConn + ?Sized> WriteConn for &mut T {}
}

/// Sealed capability trait implemented by read-only and read-write source handles.
pub trait SourceReadAccess: sealed::ReadConn {}

/// Sealed capability trait implemented exclusively by writable source handles and transactions.
pub trait SourceWriteAccess: SourceReadAccess + sealed::WriteConn {}

impl<T: SourceReadAccess + ?Sized> SourceReadAccess for &T {}
impl<T: SourceReadAccess + ?Sized> SourceReadAccess for &mut T {}
impl<T: SourceWriteAccess + ?Sized> SourceWriteAccess for &T {}
impl<T: SourceWriteAccess + ?Sized> SourceWriteAccess for &mut T {}

/// Opaque read-only session bound to a source control database (`source.db`) and tracked pin.
pub struct SourceReadSession {
    conn: Connection,
}

impl SourceReadSession {
    pub fn open_registered(
        case_session: &(impl CaseReadAccess + ?Sized),
        case_root: &Path,
        data_source_id: &DataSourceId,
    ) -> DbResult<Self> {
        let storage =
            DataSourceRepo::find_storage_in(case_session, data_source_id)?.ok_or_else(|| {
                DbError::System(format!("Data source '{}' not found", data_source_id.0))
            })?;
        Self::open_registered_with_storage(case_root, data_source_id, &storage)
    }

    pub fn open_registered_with_storage(
        case_root: &Path,
        data_source_id: &DataSourceId,
        storage: &DataSourceStorage,
    ) -> DbResult<Self> {
        Ok(Self {
            conn: opening::open_registered_source_db_read_only_with_storage(
                case_root,
                data_source_id,
                storage,
            )?,
        })
    }

    pub fn open_at_path(path: &Path) -> DbResult<Self> {
        Ok(Self {
            conn: opening::open_source_database_read_only(path)?,
        })
    }

    pub fn source_id(&self) -> DbResult<Option<String>> {
        identity::source_id(&self.conn)
    }

    pub fn generation_name(&self) -> DbResult<String> {
        generation::generation_name(&self.conn)
    }

    pub fn bound_generation_root(&self, data_source_id: &DataSourceId) -> DbResult<PathBuf> {
        generation::bound_source_generation_root(&self.conn, data_source_id)
    }

    pub fn schema_version(&self) -> DbResult<Option<String>> {
        runner::current_version(&self.conn)
    }

    pub fn open_store(&self) -> DbResult<Option<SourceReadHandle>> {
        Ok(runtime::open_store(&self.conn)?.map(|store| store.database().read_handle()))
    }

    pub fn require_store(&self) -> DbResult<SourceReadHandle> {
        Ok(runtime::require_source_store(&self.conn)?
            .database()
            .read_handle())
    }

    pub fn verify_integrity(&self) -> DbResult<()> {
        opening::verify_source_db_integrity(&self.conn)
    }

    pub fn with_read_snapshot<T, E>(
        &mut self,
        f: impl FnOnce(&SourceReadSnapshot<'_>) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError>,
    {
        let tx = Transaction::new(&mut self.conn, TransactionBehavior::Deferred)
            .map_err(DbError::from)?;
        let snapshot = SourceReadSnapshot { tx };
        let value = f(&snapshot)?;
        snapshot.tx.finish().map_err(DbError::from)?;
        Ok(value)
    }
}

/// Consistent read-only SQLite snapshot scoped to `SourceReadSession::with_read_snapshot`.
pub struct SourceReadSnapshot<'a> {
    tx: Transaction<'a>,
}

impl SourceReadSnapshot<'_> {
    pub fn source_id(&self) -> DbResult<Option<String>> {
        identity::source_id(&self.tx)
    }

    pub fn generation_name(&self) -> DbResult<String> {
        generation::generation_name(&self.tx)
    }

    pub fn bound_generation_root(&self, data_source_id: &DataSourceId) -> DbResult<PathBuf> {
        generation::bound_source_generation_root(&self.tx, data_source_id)
    }

    pub fn open_store(&self) -> DbResult<Option<SourceReadHandle>> {
        Ok(runtime::open_store(&self.tx)?.map(|store| store.database().read_handle()))
    }

    pub fn require_store(&self) -> DbResult<SourceReadHandle> {
        Ok(runtime::require_source_store(&self.tx)?
            .database()
            .read_handle())
    }
}

/// Opaque read-write session bound to a source control database (`source.db`) and tracked pin.
pub struct SourceWriteSession {
    conn: Connection,
}

impl SourceWriteSession {
    pub fn open_or_create(case_root: &Path, data_source_id: &DataSourceId) -> DbResult<Self> {
        Ok(Self {
            conn: opening::open_source_db(case_root, data_source_id)?,
        })
    }

    pub fn open_at_path(path: &Path, source_id: &str) -> DbResult<Self> {
        Ok(Self {
            conn: opening::open_source_database(path, source_id)?,
        })
    }

    pub fn open_existing_at_path(path: &Path) -> DbResult<Self> {
        Ok(Self {
            conn: opening::open_existing_source_database(path)?,
        })
    }

    pub fn open_registered(
        case_session: &(impl CaseReadAccess + ?Sized),
        case_root: &Path,
        data_source_id: &DataSourceId,
    ) -> DbResult<Self> {
        let storage =
            DataSourceRepo::find_storage_in(case_session, data_source_id)?.ok_or_else(|| {
                DbError::System(format!("Data source '{}' not found", data_source_id.0))
            })?;
        Self::open_registered_with_storage(case_root, data_source_id, &storage)
    }

    pub fn open_registered_with_storage(
        case_root: &Path,
        data_source_id: &DataSourceId,
        storage: &DataSourceStorage,
    ) -> DbResult<Self> {
        Ok(Self {
            conn: opening::open_registered_source_db_with_storage(
                case_root,
                data_source_id,
                storage,
            )?,
        })
    }

    pub fn source_id(&self) -> DbResult<Option<String>> {
        identity::source_id(&self.conn)
    }

    pub fn generation_name(&self) -> DbResult<String> {
        generation::generation_name(&self.conn)
    }

    pub fn bound_generation_root(&self, data_source_id: &DataSourceId) -> DbResult<PathBuf> {
        generation::bound_source_generation_root(&self.conn, data_source_id)
    }

    pub fn schema_version(&self) -> DbResult<Option<String>> {
        runner::current_version(&self.conn)
    }

    pub fn open_store(&self) -> DbResult<Option<Arc<SourceStore>>> {
        runtime::open_store(&self.conn)
    }

    pub fn open_store_for_write(&self) -> DbResult<Option<Arc<SourceStore>>> {
        runtime::open_store_for_write(&self.conn)
    }

    pub fn require_store(&self) -> DbResult<Arc<SourceStore>> {
        runtime::require_source_store(&self.conn)
    }

    pub fn checkpoint_wal(&self) -> DbResult<()> {
        opening::checkpoint_source_db(&self.conn)
    }

    pub fn verify_integrity(&self) -> DbResult<()> {
        opening::verify_source_db_integrity(&self.conn)
    }

    pub fn in_transaction(&self) -> bool {
        !self.conn.is_autocommit()
    }

    pub fn with_immediate_tx<T, E>(
        &mut self,
        f: impl FnOnce(&mut SourceWriteTx<'_>) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError>,
    {
        self.with_tx(TransactionBehavior::Immediate, f)
    }

    pub fn with_deferred_tx<T, E>(
        &mut self,
        f: impl FnOnce(&mut SourceWriteTx<'_>) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError>,
    {
        self.with_tx(TransactionBehavior::Deferred, f)
    }

    fn with_tx<T, E>(
        &mut self,
        behavior: TransactionBehavior,
        f: impl FnOnce(&mut SourceWriteTx<'_>) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError>,
    {
        let tx = Transaction::new(&mut self.conn, behavior).map_err(DbError::from)?;
        let mut handle = SourceWriteTx { tx };
        let value = f(&mut handle)?;
        handle.tx.commit().map_err(DbError::from)?;
        Ok(value)
    }
}

/// Active `source.db` write transaction scoped to a closure on `SourceWriteSession`.
pub struct SourceWriteTx<'a> {
    tx: Transaction<'a>,
}

impl SourceWriteTx<'_> {
    pub fn source_id(&self) -> DbResult<Option<String>> {
        identity::source_id(&self.tx)
    }

    pub fn generation_name(&self) -> DbResult<String> {
        generation::generation_name(&self.tx)
    }

    pub fn bind_generation(&self, name: &str) -> DbResult<()> {
        generation::bind_generation(&self.tx, name)
    }

    pub fn bind_generation_if_current(&self, expected: &str, name: &str) -> DbResult<()> {
        generation::bind_generation_if_current(&self.tx, expected, name)
    }

    pub fn open_store(&self) -> DbResult<Option<Arc<SourceStore>>> {
        runtime::open_store(&self.tx)
    }

    pub fn open_store_for_write(&self) -> DbResult<Option<Arc<SourceStore>>> {
        runtime::open_store_for_write(&self.tx)
    }

    pub fn require_store(&self) -> DbResult<Arc<SourceStore>> {
        runtime::require_source_store(&self.tx)
    }
}

impl sealed::ReadConn for SourceReadSession {
    fn raw_conn(&self, _key: sealed::AccessKey) -> &Connection {
        &self.conn
    }
}
impl SourceReadAccess for SourceReadSession {}

impl sealed::ReadConn for SourceReadSnapshot<'_> {
    fn raw_conn(&self, _key: sealed::AccessKey) -> &Connection {
        &self.tx
    }
}
impl SourceReadAccess for SourceReadSnapshot<'_> {}

impl sealed::ReadConn for SourceWriteSession {
    fn raw_conn(&self, _key: sealed::AccessKey) -> &Connection {
        &self.conn
    }
}
impl sealed::WriteConn for SourceWriteSession {}
impl SourceReadAccess for SourceWriteSession {}
impl SourceWriteAccess for SourceWriteSession {}

impl sealed::ReadConn for SourceWriteTx<'_> {
    fn raw_conn(&self, _key: sealed::AccessKey) -> &Connection {
        &self.tx
    }
}
impl sealed::WriteConn for SourceWriteTx<'_> {}
impl SourceReadAccess for SourceWriteTx<'_> {}
impl SourceWriteAccess for SourceWriteTx<'_> {}

impl fmt::Debug for SourceReadSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SourceReadSession").finish_non_exhaustive()
    }
}

impl fmt::Debug for SourceReadSnapshot<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SourceReadSnapshot").finish_non_exhaustive()
    }
}

impl fmt::Debug for SourceWriteSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SourceWriteSession").finish_non_exhaustive()
    }
}

impl fmt::Debug for SourceWriteTx<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SourceWriteTx").finish_non_exhaustive()
    }
}
