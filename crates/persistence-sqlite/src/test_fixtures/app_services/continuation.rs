//! Named case fixtures for app-services continuation acceptance tests.

use std::{
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, UNIX_EPOCH},
};

use rusqlite::hooks::{AuthAction, AuthContext, Authorization, TransactionOperation};

use crate::{
    repositories::source_revision_repo::SourceRevisionRepo, session::read_conn, CaseReadAccess,
    CaseWriteSession, DbError, DbResult,
};

/// Replace a nested source's parent immediately before its next transaction begins.
pub fn replace_nested_parent_on_begin(
    session: &mut CaseWriteSession,
    case_id: &str,
    source_id: &str,
) -> DbResult<Arc<AtomicBool>> {
    let path = session
        .database_path()
        .ok_or_else(|| DbError::System("nested parent fixture requires a persisted case".into()))?;
    let writer = CaseWriteSession::open_existing(&path)?;
    let (_, mut content) = SourceRevisionRepo::new(&writer).current(case_id, source_id)?;
    content.acquisition_id =
        domain::structure::AcquisitionId(format!("replaced:{}", uuid::Uuid::new_v4()));
    let writer = Mutex::new(writer);
    let case_id = case_id.to_owned();
    let source_id = source_id.to_owned();
    let published = Arc::new(AtomicBool::new(false));
    let publication = Arc::clone(&published);
    session
        .test_connection_mut()
        .authorizer(Some(move |context: AuthContext<'_>| {
            if matches!(
                context.action,
                AuthAction::Transaction {
                    operation: TransactionOperation::Begin,
                }
            ) && !publication.load(Ordering::Acquire)
            {
                SourceRevisionRepo::new(&*writer.lock().unwrap())
                    .bind(&case_id, &source_id, &content, true)
                    .unwrap();
                publication.store(true, Ordering::Release);
            }
            Authorization::Allow
        }))?;
    Ok(published)
}

/// Touch the nested evidence parent while the owning transaction prepares to commit.
pub fn touch_nested_parent_on_commit(
    session: &mut CaseWriteSession,
    path: &Path,
) -> DbResult<Arc<AtomicBool>> {
    let path = path.to_owned();
    let changed = Arc::new(AtomicBool::new(false));
    let change = Arc::clone(&changed);
    session
        .test_connection_mut()
        .authorizer(Some(move |context: AuthContext<'_>| {
            if matches!(
                context.action,
                AuthAction::Transaction {
                    operation: TransactionOperation::Unknown,
                }
            ) && !change.load(Ordering::Acquire)
            {
                let file = std::fs::OpenOptions::new().write(true).open(&path).unwrap();
                file.set_modified(UNIX_EPOCH + Duration::from_secs(1_700_000_000))
                    .unwrap();
                change.store(true, Ordering::Release);
            }
            Authorization::Allow
        }))?;
    Ok(changed)
}

/// Count the three nested-publication tables that must roll back together.
pub fn nested_registration_counts(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<[u64; 3]> {
    let connection = read_conn(session);
    Ok([
        connection.query_row("SELECT COUNT(*) FROM nested_range_sources", [], |row| {
            row.get(0)
        })?,
        connection.query_row("SELECT COUNT(*) FROM nested_evidence_lineage", [], |row| {
            row.get(0)
        })?,
        connection.query_row("SELECT COUNT(*) FROM structure_view_inputs", [], |row| {
            row.get(0)
        })?,
    ])
}

/// Recognize the exact SQLite failure raised by a rejected publication commit fence.
pub fn is_commit_hook_constraint(error: &DbError) -> bool {
    matches!(
        error,
        DbError::Sqlite(rusqlite::Error::SqliteFailure(error, _))
            if error.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_COMMITHOOK
    )
}
