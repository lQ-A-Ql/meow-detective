use crate::{
    control::{generation, identity, opening},
    migrations::runner,
    runtime,
};
use domain::DataSourceId;
use persistence_fjall::{SourceReadHandle, SourceStore};
use persistence_sqlite::repositories::DataSourceRepo;
use persistence_sqlite::repositories::DataSourceStorage;
use persistence_sqlite::CaseReadAccess;
use persistence_sqlite::DbError;
use persistence_sqlite::DbResult;
use rusqlite::{Connection, Transaction, TransactionBehavior};
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;

mod access;
mod operations;
use access::sealed;
pub(crate) use access::{read_conn, write_conn, SourceWriteRef};
pub use access::{
    ReadOnly, ReadWrite, SourceAccessMode, SourceInterruptHandle, SourceReadAccess, SourceReadRef,
    SourceReadView, SourceWriteAccess, SourceWriteMode,
};

/// Opaque read-only session bound to a source control database (`source.db`) and tracked pin.
pub struct SourceReadSession {
    conn: Connection,
    generation: Option<SourceReadHandle>,
    generation_storage: Option<Arc<SourceStore>>,
}

impl SourceReadSession {
    #[cfg(feature = "test-fixtures")]
    pub(crate) fn test_connection_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    pub(crate) fn from_connection(conn: Connection) -> Self {
        Self {
            conn,
            generation: None,
            generation_storage: None,
        }
    }

    pub fn open_registered(
        case_session: &(impl CaseReadAccess + ?Sized),
        case_root: &Path,
        data_source_id: &DataSourceId,
    ) -> DbResult<Self> {
        let storage = DataSourceRepo::new(case_session)
            .find_storage(data_source_id)?
            .ok_or_else(|| {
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
            generation: None,
            generation_storage: None,
            conn: opening::open_registered_source_db_read_only_with_storage_raw(
                case_root,
                data_source_id,
                storage,
            )?,
        })
    }

    /// Freeze the control connection for an owned read scope; dropping the session rolls it back.
    pub fn begin_snapshot(&mut self) -> DbResult<()> {
        if !self.conn.is_autocommit() {
            return Err(DbError::System(
                "source read snapshot is already active".into(),
            ));
        }
        self.conn.execute_batch("BEGIN DEFERRED")?;
        Ok(())
    }

    pub fn open_at_path(path: &Path) -> DbResult<Self> {
        Ok(Self {
            generation: None,
            generation_storage: None,
            conn: opening::open_source_database_read_only_raw(path)?,
        })
    }

    pub fn open_registered_generation(
        case: &(impl CaseReadAccess + ?Sized),
        root: &Path,
        id: &DataSourceId,
        name: &str,
    ) -> DbResult<Self> {
        generation::validate_generation_name(name)?;
        let mut session = Self::open_registered(case, root, id)?;
        session.begin_snapshot()?;
        identity::require_owner(&session.conn, &id.0)?;
        let database = session
            .conn
            .path()
            .ok_or_else(|| DbError::System("source control database has no path".into()))?;
        let directory = Path::new(database)
            .parent()
            .ok_or_else(|| DbError::System("source database has no directory".into()))?;
        let directory = std::fs::canonicalize(directory)?;
        let target = std::fs::canonicalize(directory.join(name))?;
        if target.parent() != Some(directory.as_path()) {
            return Err(DbError::System(
                "source generation is outside its source directory".into(),
            ));
        }
        persistence_fjall::read_source_generation_manifest_at_path(&target, &id.0)
            .map_err(|error| DbError::System(error.to_string()))?;
        let storage = runtime::pin_source_store_at_path_raw(&target)?;
        session.generation = Some(storage.database().read_handle());
        session.generation_storage = Some(storage);
        Ok(session)
    }

    pub fn source_id(&self) -> DbResult<Option<String>> {
        identity::source_id_raw(&self.conn)
    }

    pub fn generation_name(&self) -> DbResult<String> {
        if let Some(store) = &self.generation {
            return store
                .path()
                .file_name()
                .and_then(|name| name.to_str())
                .map(str::to_owned)
                .ok_or_else(|| DbError::System("source generation name is invalid".into()));
        }
        generation::generation_name_raw(&self.conn)
    }

    pub fn bound_generation_root(&self, data_source_id: &DataSourceId) -> DbResult<PathBuf> {
        identity::require_owner(&self.conn, &data_source_id.0)?;
        if let Some(store) = &self.generation {
            return Ok(store.path().to_path_buf());
        }
        generation::bound_source_generation_root_raw(&self.conn, data_source_id)
    }

    pub fn schema_version(&self) -> DbResult<Option<String>> {
        runner::current_version(&self.conn)
    }

    pub fn open_store(&self) -> DbResult<Option<SourceReadHandle>> {
        runtime::open_store(self)
    }

    pub fn require_store(&self) -> DbResult<SourceReadHandle> {
        runtime::require_source_store(self)
    }

    pub fn verify_integrity(&self) -> DbResult<()> {
        opening::verify_source_db_integrity_raw(&self.conn)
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
        let snapshot = SourceReadSnapshot {
            tx,
            generation: self.generation.as_ref(),
        };
        let value = f(&snapshot)?;
        snapshot.tx.finish().map_err(DbError::from)?;
        Ok(value)
    }
}

/// Consistent read-only SQLite snapshot scoped to `SourceReadSession::with_read_snapshot`.
pub struct SourceReadSnapshot<'a> {
    tx: Transaction<'a>,
    generation: Option<&'a SourceReadHandle>,
}

impl SourceReadSnapshot<'_> {
    pub fn source_id(&self) -> DbResult<Option<String>> {
        identity::source_id_raw(&self.tx)
    }

    pub fn generation_name(&self) -> DbResult<String> {
        generation::generation_name(self)
    }

    pub fn bound_generation_root(&self, data_source_id: &DataSourceId) -> DbResult<PathBuf> {
        generation::bound_source_generation_root(self, data_source_id)
    }

    pub fn open_store(&self) -> DbResult<Option<SourceReadHandle>> {
        runtime::open_store(self)
    }

    pub fn require_store(&self) -> DbResult<SourceReadHandle> {
        runtime::require_source_store(self)
    }
}

/// Opaque read-write session bound to a source control database (`source.db`) and tracked pin.
pub struct SourceWriteSession {
    conn: Connection,
    fences: Option<persistence_sqlite::FenceState>,
}

impl SourceWriteSession {
    pub fn set_busy_timeout(&self, timeout: std::time::Duration) -> DbResult<()> {
        self.conn.busy_timeout(timeout)?;
        Ok(())
    }

    pub fn open_in_memory(source_id: &str) -> DbResult<Self> {
        persistence_sqlite::ensure_sqlite_runtime_configured();
        let conn = Connection::open_in_memory()?;
        conn.execute_batch("PRAGMA foreign_keys=ON;")?;
        runner::run_source_all(&conn)?;
        identity::configure_source_identity_raw(&conn, source_id)?;
        generation::configure_source_fjall_raw(&conn, Path::new("source.db"))?;
        Ok(Self::from_connection(conn))
    }

    pub(crate) fn from_connection(conn: Connection) -> Self {
        Self { conn, fences: None }
    }

    pub fn open_or_create(case_root: &Path, data_source_id: &DataSourceId) -> DbResult<Self> {
        Ok(Self {
            fences: None,
            conn: opening::open_source_db_raw(case_root, data_source_id)?,
        })
    }

    pub fn open_at_path(path: &Path, source_id: &str) -> DbResult<Self> {
        Ok(Self {
            fences: None,
            conn: opening::open_source_database_raw(path, source_id)?,
        })
    }

    pub fn open_existing_at_path(path: &Path) -> DbResult<Self> {
        Ok(Self {
            fences: None,
            conn: opening::open_existing_source_database_raw(path)?,
        })
    }

    pub fn open_registered(
        case_session: &(impl CaseReadAccess + ?Sized),
        case_root: &Path,
        data_source_id: &DataSourceId,
    ) -> DbResult<Self> {
        let storage = DataSourceRepo::new(case_session)
            .find_storage(data_source_id)?
            .ok_or_else(|| {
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
            fences: None,
            conn: opening::open_registered_source_db_with_storage_raw(
                case_root,
                data_source_id,
                storage,
            )?,
        })
    }

    pub fn source_id(&self) -> DbResult<Option<String>> {
        identity::source_id_raw(&self.conn)
    }

    pub fn generation_name(&self) -> DbResult<String> {
        generation::generation_name_raw(&self.conn)
    }

    pub fn bound_generation_root(&self, data_source_id: &DataSourceId) -> DbResult<PathBuf> {
        generation::bound_source_generation_root_raw(&self.conn, data_source_id)
    }

    pub fn schema_version(&self) -> DbResult<Option<String>> {
        runner::current_version(&self.conn)
    }

    pub fn open_store(&self) -> DbResult<Option<Arc<SourceStore>>> {
        runtime::open_store_raw(&self.conn)
    }

    pub fn open_store_for_write(&self) -> DbResult<Option<Arc<SourceStore>>> {
        runtime::open_store_for_write_raw(&self.conn)
    }

    pub fn require_store(&self) -> DbResult<Arc<SourceStore>> {
        runtime::require_source_store_raw(&self.conn)
    }

    pub fn checkpoint_wal(&self) -> DbResult<()> {
        opening::checkpoint_source_db_raw(&self.conn)
    }

    pub fn verify_integrity(&self) -> DbResult<()> {
        opening::verify_source_db_integrity_raw(&self.conn)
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
        identity::source_id_raw(&self.tx)
    }

    pub fn generation_name(&self) -> DbResult<String> {
        generation::generation_name_raw(&self.tx)
    }

    pub fn bind_generation(&self, name: &str) -> DbResult<()> {
        generation::bind_generation_raw(&self.tx, name)
    }

    pub fn bind_generation_if_current(&self, expected: &str, name: &str) -> DbResult<()> {
        generation::bind_generation_if_current_raw(&self.tx, expected, name)
    }

    pub fn open_store(&self) -> DbResult<Option<Arc<SourceStore>>> {
        runtime::open_store_raw(&self.tx)
    }

    pub fn open_store_for_write(&self) -> DbResult<Option<Arc<SourceStore>>> {
        runtime::open_store_for_write_raw(&self.tx)
    }

    pub fn require_store(&self) -> DbResult<Arc<SourceStore>> {
        runtime::require_source_store_raw(&self.tx)
    }
}

impl sealed::ReadConn for SourceReadSession {
    fn read_store_pin(&self, _: sealed::AccessKey) -> Option<&SourceReadHandle> {
        self.generation.as_ref()
    }
    fn raw_conn(&self, _key: sealed::AccessKey) -> &Connection {
        &self.conn
    }
}
impl SourceReadAccess for SourceReadSession {
    type Mode = ReadOnly;
}

impl sealed::ReadConn for SourceReadSnapshot<'_> {
    fn read_store_pin(&self, _: sealed::AccessKey) -> Option<&SourceReadHandle> {
        self.generation
    }
    fn raw_conn(&self, _key: sealed::AccessKey) -> &Connection {
        &self.tx
    }
}
impl SourceReadAccess for SourceReadSnapshot<'_> {
    type Mode = ReadOnly;
}

impl sealed::ReadConn for SourceWriteSession {
    fn raw_conn(&self, _key: sealed::AccessKey) -> &Connection {
        &self.conn
    }
}
impl sealed::WriteConn for SourceWriteSession {}
impl SourceReadAccess for SourceWriteSession {
    type Mode = ReadWrite;
}
impl SourceWriteAccess for SourceWriteSession {}

impl sealed::ReadConn for SourceWriteTx<'_> {
    fn raw_conn(&self, _key: sealed::AccessKey) -> &Connection {
        &self.tx
    }
}
impl sealed::WriteConn for SourceWriteTx<'_> {}
impl SourceReadAccess for SourceWriteTx<'_> {
    type Mode = ReadWrite;
}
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
