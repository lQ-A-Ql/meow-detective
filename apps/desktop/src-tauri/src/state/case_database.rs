//! Sessions retain shared case access until the opaque database owner drops.
use app_services::cases::{CaseReadSession, CaseWriteSession};
use std::sync::{Arc, Mutex};

use tokio::sync::OwnedRwLockReadGuard;
use transport::CommandError;

use super::AppState;

pub(crate) type CaseAccess = Arc<OwnedRwLockReadGuard<()>>;

pub type SharedCaseReadPool =
    Arc<Mutex<Option<(std::path::PathBuf, Arc<app_services::cases::ReadOnlyDbPool>)>>>;

pub struct CaseWriteConnection {
    // Drop the database handle before releasing case access.
    connection: CaseWriteSession,
    _access: CaseAccess,
}

pub struct CaseReadConnection {
    connection: CaseReadSession,
    _access: CaseAccess,
}

impl CaseWriteConnection {
    pub(super) fn new(connection: CaseWriteSession, access: CaseAccess) -> Self {
        Self {
            connection,
            _access: access,
        }
    }
}

impl CaseReadConnection {
    pub(super) fn new(connection: CaseReadSession, access: CaseAccess) -> Self {
        Self {
            connection,
            _access: access,
        }
    }
}

impl CaseWriteConnection {
    pub fn session(&self) -> &CaseWriteSession {
        &self.connection
    }

    pub fn session_mut(&mut self) -> &mut CaseWriteSession {
        &mut self.connection
    }
}

impl CaseReadConnection {
    pub fn session(&self) -> &CaseReadSession {
        &self.connection
    }

    pub fn session_mut(&mut self) -> &mut CaseReadSession {
        &mut self.connection
    }
}
impl std::fmt::Debug for CaseWriteConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CaseWriteConnection")
            .finish_non_exhaustive()
    }
}

impl std::fmt::Debug for CaseReadConnection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CaseReadConnection").finish_non_exhaustive()
    }
}

impl AppState {
    pub(crate) fn clear_case_read_pool(&self) -> Result<(), CommandError> {
        let mut pool = self
            .read_pool
            .lock()
            .map_err(|error| CommandError::from_lock_error("Case read pool", error))?;
        *pool = None;
        Ok(())
    }

    /// Apply the canonical writer policy during an exclusive lifecycle operation.
    pub(super) fn init_db_pragmas(&self) -> Result<(), CommandError> {
        self.get_transition_connection().map(drop)
    }

    /// Get a fresh writable connection to the active case's database.
    /// Read-only browsing and preview commands use `get_read_connection`.
    pub fn get_connection(&self) -> Result<CaseWriteConnection, CommandError> {
        let access = self.case_access()?;
        let connection = self.get_transition_connection()?;
        Ok(CaseWriteConnection::new(connection, access))
    }

    /// Lifecycle code already owns exclusive case access and cannot acquire
    /// another shared lease. This path never creates or migrates a database.
    pub(super) fn get_transition_connection(&self) -> Result<CaseWriteSession, CommandError> {
        let guard = self
            .active_case
            .lock()
            .map_err(|error| CommandError::from_lock_error("Case", error))?;
        let active = guard.as_ref().ok_or_else(CommandError::no_active_case)?;
        let db_path = active.db_path();
        drop(guard);
        CaseWriteSession::open_existing(&db_path).map_err(CommandError::from_typed_service_error)
    }

    /// Acquire a pooled read-only case connection. The pool is replaced when
    /// the active case path changes, so a closed case cannot retain its DB.
    pub fn get_read_connection(&self) -> Result<CaseReadConnection, CommandError> {
        let access = self.case_access()?;
        let db_path = {
            let guard = self
                .active_case
                .lock()
                .map_err(|error| CommandError::from_lock_error("Case", error))?;
            guard
                .as_ref()
                .ok_or_else(CommandError::no_active_case)?
                .db_path()
        };
        let pool = read_pool_for(&self.read_pool, &db_path)?;
        // Do not hold the registry mutex while waiting for a pool slot. A
        // long-running read must not block case close or replacement of the
        // pool for another active case.
        let connection = pool.get().map_err(CommandError::from_typed_service_error)?;
        Ok(CaseReadConnection::new(connection, access))
    }

    /// Borrow an opaque session while the captured case lease remains held.
    pub(crate) fn with_case_read_session<T>(
        &self,
        expected: &super::case_access::ActiveCaseSnapshot,
        operation: impl FnOnce(&mut app_services::cases::CaseReadSession) -> Result<T, CommandError>,
    ) -> Result<T, CommandError> {
        self.case_session_reader()
            .with_case_read_session(expected, operation)
    }

    pub(crate) fn with_case_write_session<T>(
        &self,
        expected: &super::case_access::ActiveCaseSnapshot,
        operation: impl FnOnce(&mut CaseWriteSession) -> Result<T, CommandError>,
    ) -> Result<T, CommandError> {
        self.with_active_case(expected, |_| Ok(()))?;
        let mut session = CaseWriteSession::open_existing(&expected.db_path())
            .map_err(CommandError::from_typed_service_error)?;
        operation(&mut session)
    }

    pub(crate) fn case_access(&self) -> Result<CaseAccess, CommandError> {
        self.case_lifecycle
            .clone()
            .try_read_owned()
            .map(Arc::new)
            .map_err(|_| CommandError::conflict("Case lifecycle transition is in progress"))
    }

    pub(crate) async fn wait_case_access(&self) -> CaseAccess {
        Arc::new(self.case_lifecycle.clone().read_owned().await)
    }

    pub(crate) fn try_case_transition(
        &self,
    ) -> Result<tokio::sync::OwnedRwLockWriteGuard<()>, CommandError> {
        self.case_lifecycle
            .clone()
            .try_write_owned()
            .map_err(|_| CommandError::conflict("Case lifecycle transition is in progress"))
    }
}

impl super::case_access::CaseSessionReader {
    pub(crate) fn with_case_read_session<T>(
        &self,
        expected: &super::case_access::ActiveCaseSnapshot,
        operation: impl FnOnce(&mut CaseReadSession) -> Result<T, CommandError>,
    ) -> Result<T, CommandError> {
        self.with_active_case(expected, |_| Ok(()))?;
        let pool = read_pool_for(&self.read_pool, &expected.db_path())?;
        let mut session = pool
            .acquire_session()
            .map_err(CommandError::from_typed_service_error)?;
        operation(&mut session)
    }
}

fn read_pool_for(
    shared: &SharedCaseReadPool,
    db_path: &std::path::Path,
) -> Result<Arc<app_services::cases::ReadOnlyDbPool>, CommandError> {
    {
        let pool = shared
            .lock()
            .map_err(|error| CommandError::from_lock_error("Case read pool", error))?;
        if let Some((_, pool)) = pool.as_ref().filter(|(path, _)| path == db_path) {
            return Ok(Arc::clone(pool));
        }
    }
    // Opening SQLite/r2d2 can block. Keep it outside the registry lock.
    let candidate = Arc::new(
        app_services::cases::ReadOnlyDbPool::open(db_path)
            .map_err(CommandError::from_typed_service_error)?,
    );
    let mut pool = shared
        .lock()
        .map_err(|error| CommandError::from_lock_error("Case read pool", error))?;
    if pool.as_ref().is_none_or(|(path, _)| path != db_path) {
        *pool = Some((db_path.to_path_buf(), candidate));
    }
    Ok(Arc::clone(&pool.as_ref().expect("read pool initialized").1))
}

#[cfg(test)]
#[path = "../../tests/unit/state/case_database.rs"]
mod tests;
