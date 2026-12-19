use persistence_sqlite::{DbError, DbResult};
use rusqlite::{Connection, Transaction, TransactionBehavior};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

mod sealed {
    use rusqlite::Connection;
    pub struct AccessKey;
    pub trait ReadConn {
        fn connection(&self, key: AccessKey) -> &Connection;
    }
    pub trait WriteConn: ReadConn {}
}

/// Read capability for an enumeration workspace, separate from source control storage.
pub trait StagingReadAccess: sealed::ReadConn {
    fn database_path(&self) -> Option<PathBuf> {
        read_conn(self).path().map(PathBuf::from)
    }
    fn is_autocommit(&self) -> bool {
        read_conn(self).is_autocommit()
    }
    fn logical_bytes(&self) -> DbResult<u64> {
        let (pages, size): (u64, u64) = read_conn(self).query_row(
            "SELECT (SELECT page_count FROM pragma_page_count), (SELECT page_size FROM pragma_page_size)",
            [], |row| Ok((row.get(0)?, row.get(1)?)),
        )?;
        Ok(pages.saturating_mul(size))
    }
}

/// Write capability implemented only by owned staging sessions and scoped transactions.
pub trait StagingWriteAccess: StagingReadAccess + sealed::WriteConn {
    fn file_writer(&self) -> DbResult<super::FileEntryWriter<'_>> {
        super::FileEntryWriter::new(read_conn(self))
    }
    fn mft_writer(&self) -> DbResult<super::MftFactWriter<'_>> {
        super::MftFactWriter::new(read_conn(self))
    }
    fn ntfs_index_writer(&self) -> DbResult<super::NtfsIndexWriter<'_>> {
        super::NtfsIndexWriter::new(read_conn(self))
    }
}

pub(crate) fn read_conn<S: StagingReadAccess + ?Sized>(session: &S) -> &Connection {
    session.connection(sealed::AccessKey)
}

/// Owns the single writer connection of a partition enumeration workspace.
pub struct StagingSession {
    conn: Connection,
    _cache_hold: Option<Box<dyn Send + Sync>>,
}

impl StagingSession {
    pub(crate) fn from_connection(conn: Connection) -> Self {
        Self {
            conn,
            _cache_hold: None,
        }
    }

    pub fn open_partition(case_root: &Path, source_id: &str, partition: usize) -> DbResult<Self> {
        crate::repositories::staging_repo::StagingRepo::open_partition(
            case_root, source_id, partition,
        )
    }

    pub fn open_partition_with_cache_reservation(
        case_root: &Path,
        source_id: &str,
        partition: usize,
        reserve: impl FnOnce(u64) -> std::io::Result<Box<dyn Send + Sync>>,
    ) -> DbResult<Self> {
        let bytes = crate::repositories::staging_repo::STAGING_CACHE_SIZE_KIB as u64 * 1024;
        let hold = reserve(bytes)?;
        let mut session = Self::open_partition(case_root, source_id, partition)?;
        session._cache_hold = Some(hold);
        Ok(session)
    }

    pub fn mark_partition_merged(
        case_root: &Path,
        source_id: &str,
        partition: usize,
    ) -> DbResult<()> {
        let path = case_root
            .join("staging")
            .join(source_id)
            .join(format!("enum_partition_{partition}.db"));
        let conn = crate::control::database::open_database(
            &path,
            rusqlite::OpenFlags::SQLITE_OPEN_READ_WRITE,
        )?;
        super::StagingRepo::set_staging_meta(&Self::from_connection(conn), "merged", "true")
    }

    pub fn with_deferred_tx<T, E>(
        &mut self,
        action: impl FnOnce(&mut StagingTx<'_>) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError>,
    {
        self.with_deferred_tx_observed(action, |_, _| {})
    }

    /// Reports only the commit duration; statement and reader work remains in the caller's phases.
    pub fn with_deferred_tx_observed<T, E>(
        &mut self,
        action: impl FnOnce(&mut StagingTx<'_>) -> Result<T, E>,
        observe_commit: impl FnOnce(Duration, bool),
    ) -> Result<T, E>
    where
        E: From<DbError>,
    {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Deferred)
            .map_err(DbError::from)?;
        let mut scope = StagingTx { tx };
        let result = action(&mut scope)?;
        let started = Instant::now();
        let committed = scope.tx.commit().map_err(DbError::from);
        observe_commit(started.elapsed(), committed.is_ok());
        committed?;
        Ok(result)
    }

    pub fn connection_policy(&self) -> DbResult<super::StagingConnectionPolicy> {
        super::policy::read(&self.conn)
    }
}

/// Closure-scoped transaction which never exposes its underlying SQLite transaction.
pub struct StagingTx<'a> {
    tx: Transaction<'a>,
}

impl sealed::ReadConn for StagingSession {
    fn connection(&self, _: sealed::AccessKey) -> &Connection {
        &self.conn
    }
}
impl sealed::WriteConn for StagingSession {}
impl StagingReadAccess for StagingSession {}
impl StagingWriteAccess for StagingSession {}
impl sealed::ReadConn for StagingTx<'_> {
    fn connection(&self, _: sealed::AccessKey) -> &Connection {
        &self.tx
    }
}
impl sealed::WriteConn for StagingTx<'_> {}
impl StagingReadAccess for StagingTx<'_> {}
impl StagingWriteAccess for StagingTx<'_> {}
