mod durability;
mod fence;
mod operations;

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
use std::sync::atomic::{AtomicU64, Ordering};

static NEXT_SESSION_ID: AtomicU64 = AtomicU64::new(1);

fn next_session_id() -> u64 {
    NEXT_SESSION_ID.fetch_add(1, Ordering::Relaxed)
}

mod sealed {
    use rusqlite::Connection;

    pub struct AccessKey;

    pub trait ReadConn {
        fn raw_conn(&self, _key: AccessKey) -> &Connection;
    }

    pub trait WriteConn: ReadConn {}

    pub trait Mode {}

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

/// Sealed marker for the capability carried by a case repository.
pub trait CaseAccessMode: sealed::Mode {}

/// Read-only repository capability.
#[derive(Debug, Clone, Copy)]
pub struct ReadOnly;

/// Writable repository capability, issued only by the case store owner.
#[derive(Debug, Clone, Copy)]
pub struct ReadWrite;

impl sealed::Mode for ReadOnly {}
impl sealed::Mode for ReadWrite {}
impl CaseAccessMode for ReadOnly {}
impl CaseAccessMode for ReadWrite {}

/// Sealed marker required by every repository mutation.
pub trait CaseWriteMode: CaseAccessMode {}
impl CaseWriteMode for ReadWrite {}

/// Sealed capability trait implemented by read-only and read-write case handles.
pub trait CaseReadAccess: sealed::ReadConn {
    type Mode: CaseAccessMode;

    fn read(&self) -> CaseReadView<'_> {
        CaseReadView {
            conn: read_conn(self),
        }
    }

    fn case_root(&self) -> DbResult<Option<PathBuf>> {
        case_root_from_connection(read_conn(self))
    }

    fn current_schema_version(&self) -> DbResult<Option<String>> {
        runner::current_version(read_conn(self))
    }

    fn in_transaction(&self) -> bool {
        !read_conn(self).is_autocommit()
    }

    fn is_autocommit(&self) -> bool {
        read_conn(self).is_autocommit()
    }

    fn total_changes(&self) -> u64 {
        read_conn(self).total_changes()
    }

    fn has_legacy_detail_tables(&self) -> DbResult<bool> {
        Ok(read_conn(self).query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name IN ('file_entries','artifacts','timeline_events')",
            [], |row| row.get::<_, u64>(0),
        )? > 0)
    }

    fn data_version(&self) -> DbResult<i64> {
        Ok(read_conn(self).query_row("PRAGMA data_version", [], |row| row.get(0))?)
    }

    fn database_path(&self) -> Option<PathBuf> {
        read_conn(self).path().map(PathBuf::from)
    }

    fn interrupt_handle(&self) -> CaseInterruptHandle {
        CaseInterruptHandle(read_conn(self).get_interrupt_handle())
    }
}

/// Borrowed read-only view of any opaque case capability.
#[derive(Clone, Copy)]
pub struct CaseReadView<'a> {
    conn: &'a Connection,
}

impl CaseReadView<'_> {
    /// Check that a write capability belongs to the very same case connection.
    pub fn shares_connection(&self, writer: &dyn CaseWriteAccess) -> bool {
        std::ptr::eq(self.conn, read_conn(writer))
    }
}

/// Cancellation handle that does not expose a SQLite connection.
pub struct CaseInterruptHandle(rusqlite::InterruptHandle);

impl CaseInterruptHandle {
    pub fn interrupt(&self) {
        self.0.interrupt();
    }
}

/// Sealed capability trait implemented exclusively by writable case handles and transactions.
pub trait CaseWriteAccess: CaseReadAccess<Mode = ReadWrite> + sealed::WriteConn {}

impl<T: CaseReadAccess + ?Sized> CaseReadAccess for &T {
    type Mode = T::Mode;
}
impl<T: CaseReadAccess + ?Sized> CaseReadAccess for &mut T {
    type Mode = T::Mode;
}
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
    #[cfg(feature = "test-fixtures")]
    pub(crate) fn test_connection_mut(&mut self) -> &mut Connection {
        self.inner.conn_mut()
    }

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
    identity: u64,
    fences: Option<fence::FenceState>,
}

impl CaseWriteSession {
    #[cfg(feature = "test-fixtures")]
    pub(crate) fn test_connection_mut(&mut self) -> &mut Connection {
        &mut self.conn
    }

    pub(crate) fn identity(&self) -> u64 {
        self.identity
    }

    pub fn open_or_create(path: &Path) -> DbResult<Self> {
        Ok(Self {
            conn: open_or_create(path)?,
            identity: next_session_id(),
            fences: None,
        })
    }

    pub fn open_existing(path: &Path) -> DbResult<Self> {
        Ok(Self {
            conn: open_existing(path)?,
            identity: next_session_id(),
            fences: None,
        })
    }

    /// Bound lock waits before applying WAL and other connection pragmas.
    pub fn open_existing_with_busy_timeout(
        path: &Path,
        timeout: std::time::Duration,
    ) -> DbResult<Self> {
        Ok(Self {
            conn: crate::connection::open_existing_with_busy_timeout(path, timeout)?,
            identity: next_session_id(),
            fences: None,
        })
    }

    pub fn open_in_memory() -> DbResult<Self> {
        Ok(Self {
            conn: open_in_memory()?,
            identity: next_session_id(),
            fences: None,
        })
    }

    pub fn open_or_create_case_graph(path: &Path) -> DbResult<Self> {
        Ok(Self {
            conn: open_or_create_case_graph(path)?,
            identity: next_session_id(),
            fences: None,
        })
    }

    /// Initialize a new case, without changing or replacing an existing database.
    pub fn create_new_case(path: &Path) -> DbResult<Self> {
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)?;
        let session = Self::open_existing(path)?;
        runner::run_new_case(&session.conn)?;
        Ok(session)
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
        let mut handle = CaseWriteTx {
            tx,
            owner_identity: self.identity,
        };
        let value = f(&mut handle)?;
        handle.tx.commit().map_err(DbError::from)?;
        Ok(value)
    }
}

/// Active SQLite write transaction scoped to a closure on `CaseWriteSession`.
pub struct CaseWriteTx<'a> {
    tx: Transaction<'a>,
    owner_identity: u64,
}

impl<'a> CaseWriteTx<'a> {
    pub(crate) fn owner_identity(&self) -> u64 {
        self.owner_identity
    }

    pub(crate) fn transaction(&self) -> &Transaction<'a> {
        &self.tx
    }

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
impl CaseReadAccess for CaseReadSession {
    type Mode = ReadOnly;
}

impl sealed::ReadConn for CaseReadSnapshot<'_> {
    fn raw_conn(&self, _key: sealed::AccessKey) -> &Connection {
        &self.tx
    }
}
impl CaseReadAccess for CaseReadSnapshot<'_> {
    type Mode = ReadOnly;
}

impl sealed::ReadConn for CaseWriteSession {
    fn raw_conn(&self, _key: sealed::AccessKey) -> &Connection {
        &self.conn
    }
}
impl sealed::WriteConn for CaseWriteSession {}
impl CaseReadAccess for CaseWriteSession {
    type Mode = ReadWrite;
}
impl CaseWriteAccess for CaseWriteSession {}

impl sealed::ReadConn for CaseWriteTx<'_> {
    fn raw_conn(&self, _key: sealed::AccessKey) -> &Connection {
        &self.tx
    }
}
impl sealed::WriteConn for CaseWriteTx<'_> {}
impl CaseReadAccess for CaseWriteTx<'_> {
    type Mode = ReadWrite;
}

impl sealed::ReadConn for CaseReadView<'_> {
    fn raw_conn(&self, _key: sealed::AccessKey) -> &Connection {
        self.conn
    }
}
impl CaseReadAccess for CaseReadView<'_> {
    type Mode = ReadOnly;
}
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
