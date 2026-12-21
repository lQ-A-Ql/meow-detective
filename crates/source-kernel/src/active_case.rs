use chrono::{DateTime, Utc};
use domain::CaseMeta;
use persistence_sqlite::{CaseReadAccess, CaseReadView, CaseWriteSession, DbError, DbResult};
use std::path::PathBuf;
use std::sync::{Mutex, MutexGuard};

pub struct ActiveCase {
    pub meta: CaseMeta,
    pub case_root: PathBuf,
    pub opened_at: DateTime<Utc>,
    pub session_id: String,
    session: Mutex<CaseWriteSession>,
}

impl ActiveCase {
    pub fn new(meta: CaseMeta, case_root: PathBuf, session: CaseWriteSession) -> Self {
        persistence_source::lineage_archive::install_reader();
        Self {
            meta,
            case_root,
            opened_at: Utc::now(),
            session_id: uuid::Uuid::new_v4().to_string(),
            session: Mutex::new(session),
        }
    }

    pub fn with_read<T, E>(
        &self,
        operation: impl FnOnce(CaseReadView<'_>) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError>,
    {
        let session = self.write_session()?;
        operation(session.read())
    }

    pub fn with_write<T, E>(
        &self,
        operation: impl FnOnce(&mut CaseWriteSession) -> Result<T, E>,
    ) -> Result<T, E>
    where
        E: From<DbError>,
    {
        let mut session = self.write_session()?;
        operation(&mut session)
    }

    /// Retains exclusive ownership of this case's writable session until dropped.
    pub fn write_session(&self) -> DbResult<MutexGuard<'_, CaseWriteSession>> {
        self.session
            .lock()
            .map_err(|error| DbError::System(format!("Case session lock poisoned: {error}")))
    }

    pub fn db_path(&self) -> PathBuf {
        self.case_root.join("app.db")
    }
}
