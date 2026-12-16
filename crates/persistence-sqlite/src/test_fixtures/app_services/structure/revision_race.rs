//! Deterministic scheduling points for revision changes during structure range execution.

use std::{
    ffi::{c_char, c_int},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
};

use rusqlite::{
    auto_extension::{cancel_auto_extension, init_auto_extension, register_auto_extension},
    ffi,
    hooks::{AuthAction, AuthContext, Authorization, TransactionOperation},
    Connection,
};

use crate::{CaseReadAccess, CaseWriteSession, DbResult};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RevisionRacePoint {
    PreparingInputs,
    VerifyingRange,
    OpeningRangeSnapshot,
}

struct Observer {
    point: RevisionRacePoint,
    database_path: String,
    armed: AtomicBool,
    callback: Arc<dyn Fn(usize) + Send + Sync>,
}

static ACTIVE_RACE: Mutex<Option<Arc<Observer>>> = Mutex::new(None);

/// Keeps the scoped SQLite extension registration alive without exposing a connection hook.
pub struct RevisionRaceHook;

impl RevisionRaceHook {
    pub fn install(
        session: &mut CaseWriteSession,
        point: RevisionRacePoint,
        callback: impl Fn(usize) + Send + Sync + 'static,
    ) -> DbResult<Self> {
        let observer = Arc::new(Observer {
            point,
            database_path: session
                .database_path()
                .expect("fixture database path")
                .to_string_lossy()
                .into_owned(),
            armed: AtomicBool::new(false),
            callback: Arc::new(callback),
        });
        let mut active = ACTIVE_RACE.lock().unwrap();
        assert!(active.is_none());
        *active = Some(observer.clone());
        // SAFETY: the callback only installs an authorizer on the supplied live handle.
        unsafe { register_auto_extension(initialize_race_connection) }?;
        drop(active);
        install_coordinator_observer(session, observer)?;
        Ok(Self)
    }
}

impl Drop for RevisionRaceHook {
    fn drop(&mut self) {
        drop(ACTIVE_RACE.lock().unwrap().take());
        assert!(cancel_auto_extension(initialize_race_connection));
    }
}

pub fn clear_coordinator_observer(session: &mut CaseWriteSession) -> DbResult<()> {
    session
        .test_connection_mut()
        .authorizer(None::<fn(AuthContext<'_>) -> Authorization>)?;
    Ok(())
}

unsafe extern "C" fn initialize_race_connection(
    database: *mut ffi::sqlite3,
    error_message: *mut *mut c_char,
    _: *const ffi::sqlite3_api_routines,
) -> c_int {
    // SAFETY: SQLite supplies live pointers; init_auto_extension contains callback panics
    // and creates a non-owning wrapper around the supplied connection.
    unsafe { init_auto_extension(database, error_message, install_reader_observer) }
}

fn install_reader_observer(mut connection: Connection) -> rusqlite::Result<()> {
    let Some(observer) = ACTIVE_RACE.lock().unwrap().clone() else {
        return Ok(());
    };
    if connection.path() != Some(observer.database_path.as_str())
        || !connection.is_readonly(rusqlite::MAIN_DB)?
        || !std::thread::current()
            .name()
            .is_some_and(|name| name.starts_with("structure-activity-"))
    {
        return Ok(());
    }
    let mut content_reads = 0;
    connection.authorizer(Some(move |context: AuthContext<'_>| {
        match context.action {
            AuthAction::Read {
                table_name: "source_revisions",
                column_name: "content_json",
            } => {
                content_reads += 1;
            }
            AuthAction::Transaction {
                operation: TransactionOperation::Begin,
            } if observer.armed.load(Ordering::SeqCst) => {
                let selected = match observer.point {
                    RevisionRacePoint::VerifyingRange => content_reads >= 2,
                    RevisionRacePoint::OpeningRangeSnapshot => content_reads == 0,
                    RevisionRacePoint::PreparingInputs => false,
                };
                if selected {
                    (observer.callback)(content_reads);
                }
            }
            _ => {}
        }
        Authorization::Allow
    }))?;
    Ok(())
}

fn install_coordinator_observer(
    session: &mut CaseWriteSession,
    observer: Arc<Observer>,
) -> DbResult<()> {
    let mut content_reads = 0;
    session
        .test_connection_mut()
        .authorizer(Some(move |context: AuthContext<'_>| {
            match context.action {
                AuthAction::Read {
                    table_name: "source_revisions",
                    column_name: "content_json",
                } => {
                    content_reads += 1;
                    if observer.point == RevisionRacePoint::PreparingInputs
                        && observer.armed.load(Ordering::SeqCst)
                    {
                        (observer.callback)(content_reads);
                    }
                }
                AuthAction::Insert {
                    table_name: "structure_run_attempt_selections",
                }
                | AuthAction::Update {
                    table_name: "structure_runs",
                    column_name: "state",
                } => {
                    observer.armed.store(true, Ordering::SeqCst);
                }
                _ => {}
            }
            Authorization::Allow
        }))?;
    Ok(())
}
