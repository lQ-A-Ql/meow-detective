use crate::{
    connection::{
        case_root_from_connection, open_existing, open_existing_case_graph_read_only,
        open_existing_case_read_only, open_in_memory, open_or_create, open_or_create_case_graph,
    },
    migrations::runner,
    read_pool::ReadOnlyConnectionManager,
    DbError, DbResult,
};
use r2d2::PooledConnection;
use rusqlite::{Connection, Transaction, TransactionBehavior};
use std::fmt;
use std::path::{Path, PathBuf};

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

/// Sealed capability trait implemented by read-only and read-write case handles.
pub trait CaseReadAccess: sealed::ReadConn {}

/// Sealed capability trait implemented exclusively by writable case handles and transactions.
pub trait CaseWriteAccess: CaseReadAccess + sealed::WriteConn {}

impl<T: CaseReadAccess + ?Sized> CaseReadAccess for &T {}
impl<T: CaseReadAccess + ?Sized> CaseReadAccess for &mut T {}
impl<T: CaseWriteAccess + ?Sized> CaseWriteAccess for &T {}
impl<T: CaseWriteAccess + ?Sized> CaseWriteAccess for &mut T {}

pub(crate) fn read_conn<S: CaseReadAccess + ?Sized>(session: &S) -> &Connection {
    session.raw_conn(sealed::AccessKey)
}

pub(crate) fn write_conn<S: CaseWriteAccess + ?Sized>(session: &S) -> &Connection {
    session.raw_conn(sealed::AccessKey)
}

enum ReadBackend {
    Pooled(PooledConnection<ReadOnlyConnectionManager>),
    Standalone(Connection),
}

impl ReadBackend {
    fn conn(&self) -> &Connection {
        match self {
            Self::Pooled(connection) => connection,
            Self::Standalone(connection) => connection,
        }
    }

    fn conn_mut(&mut self) -> &mut Connection {
        match self {
            Self::Pooled(connection) => connection,
            Self::Standalone(connection) => connection,
        }
    }
}

/// Opaque read-only session bound to an existing case database (pooled or standalone).
pub struct CaseReadSession {
    inner: ReadBackend,
}

impl CaseReadSession {
    pub(crate) fn from_pooled(connection: PooledConnection<ReadOnlyConnectionManager>) -> Self {
        Self {
            inner: ReadBackend::Pooled(connection),
        }
    }

    pub fn open(path: &Path) -> DbResult<Self> {
        Ok(Self {
            inner: ReadBackend::Standalone(open_existing_case_read_only(path)?),
        })
    }

    pub fn open_case_graph(path: &Path) -> DbResult<Self> {
        Ok(Self {
            inner: ReadBackend::Standalone(open_existing_case_graph_read_only(path)?),
        })
    }

    pub fn case_root(&self) -> DbResult<Option<PathBuf>> {
        case_root_from_connection(self.inner.conn())
    }

    pub fn current_schema_version(&self) -> DbResult<Option<String>> {
        runner::current_version(self.inner.conn())
    }

    pub fn with_read_snapshot<T, E>(
        &mut self,
        f: impl FnOnce(&CaseReadSnapshot<'_>) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError>,
    {
        let tx = Transaction::new(self.inner.conn_mut(), TransactionBehavior::Deferred)
            .map_err(DbError::from)?;
        let snapshot = CaseReadSnapshot { tx };
        let value = f(&snapshot)?;
        snapshot.tx.finish().map_err(DbError::from)?;
        Ok(value)
    }
}

/// Consistent read-only SQLite snapshot scoped to `CaseReadSession::with_read_snapshot`.
pub struct CaseReadSnapshot<'a> {
    tx: Transaction<'a>,
}

impl CaseReadSnapshot<'_> {
    pub fn case_root(&self) -> DbResult<Option<PathBuf>> {
        case_root_from_connection(&self.tx)
    }

    pub fn current_schema_version(&self) -> DbResult<Option<String>> {
        runner::current_version(&self.tx)
    }
}

/// Opaque read-write session for opening/migrating a case database and starting closure transactions.
pub struct CaseWriteSession {
    conn: Connection,
}

impl CaseWriteSession {
    pub fn open_or_create(path: &Path) -> DbResult<Self> {
        Ok(Self {
            conn: open_or_create(path)?,
        })
    }

    pub fn open_existing(path: &Path) -> DbResult<Self> {
        Ok(Self {
            conn: open_existing(path)?,
        })
    }

    pub fn open_in_memory() -> DbResult<Self> {
        Ok(Self {
            conn: open_in_memory()?,
        })
    }

    pub fn open_or_create_case_graph(path: &Path) -> DbResult<Self> {
        Ok(Self {
            conn: open_or_create_case_graph(path)?,
        })
    }

    pub fn run_migrations(&self) -> DbResult<()> {
        let _ = runner::run_all(&self.conn)?;
        Ok(())
    }

    pub fn run_case_graph_migrations(&self) -> DbResult<()> {
        let _ = runner::run_case_graph_all(&self.conn)?;
        Ok(())
    }

    pub fn current_schema_version(&self) -> DbResult<Option<String>> {
        runner::current_version(&self.conn)
    }

    pub fn case_root(&self) -> DbResult<Option<PathBuf>> {
        case_root_from_connection(&self.conn)
    }

    pub fn in_transaction(&self) -> bool {
        !self.conn.is_autocommit()
    }

    pub fn with_immediate_tx<T, E>(
        &mut self,
        f: impl FnOnce(&mut CaseWriteTx<'_>) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError>,
    {
        self.with_tx(TransactionBehavior::Immediate, f)
    }

    pub fn with_deferred_tx<T, E>(
        &mut self,
        f: impl FnOnce(&mut CaseWriteTx<'_>) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError>,
    {
        self.with_tx(TransactionBehavior::Deferred, f)
    }

    fn with_tx<T, E>(
        &mut self,
        behavior: TransactionBehavior,
        f: impl FnOnce(&mut CaseWriteTx<'_>) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError>,
    {
        let tx = Transaction::new(&mut self.conn, behavior).map_err(DbError::from)?;
        let mut handle = CaseWriteTx { tx };
        let value = f(&mut handle)?;
        handle.tx.commit().map_err(DbError::from)?;
        Ok(value)
    }
}

/// Active SQLite write transaction scoped to a closure on `CaseWriteSession`.
pub struct CaseWriteTx<'a> {
    tx: Transaction<'a>,
}

impl CaseWriteTx<'_> {
    pub fn case_root(&self) -> DbResult<Option<PathBuf>> {
        case_root_from_connection(&self.tx)
    }

    pub fn current_schema_version(&self) -> DbResult<Option<String>> {
        runner::current_version(&self.tx)
    }
}

impl sealed::ReadConn for CaseReadSession {
    fn raw_conn(&self, _key: sealed::AccessKey) -> &Connection {
        self.inner.conn()
    }
}
impl CaseReadAccess for CaseReadSession {}

impl sealed::ReadConn for CaseReadSnapshot<'_> {
    fn raw_conn(&self, _key: sealed::AccessKey) -> &Connection {
        &self.tx
    }
}
impl CaseReadAccess for CaseReadSnapshot<'_> {}

impl sealed::ReadConn for CaseWriteSession {
    fn raw_conn(&self, _key: sealed::AccessKey) -> &Connection {
        &self.conn
    }
}
impl sealed::WriteConn for CaseWriteSession {}
impl CaseReadAccess for CaseWriteSession {}
impl CaseWriteAccess for CaseWriteSession {}

impl sealed::ReadConn for CaseWriteTx<'_> {
    fn raw_conn(&self, _key: sealed::AccessKey) -> &Connection {
        &self.tx
    }
}
impl sealed::WriteConn for CaseWriteTx<'_> {}
impl CaseReadAccess for CaseWriteTx<'_> {}
impl CaseWriteAccess for CaseWriteTx<'_> {}

impl fmt::Debug for CaseReadSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CaseReadSession").finish_non_exhaustive()
    }
}

impl fmt::Debug for CaseReadSnapshot<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CaseReadSnapshot").finish_non_exhaustive()
    }
}

impl fmt::Debug for CaseWriteSession {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CaseWriteSession").finish_non_exhaustive()
    }
}

impl fmt::Debug for CaseWriteTx<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("CaseWriteTx").finish_non_exhaustive()
    }
}
