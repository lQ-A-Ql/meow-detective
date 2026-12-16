//! Semantic fixtures for source-scope publication and invalidation tests.

use std::path::Path;

use crate::{CaseReadAccess, CaseWriteAccess, CaseWriteSession, DbResult};

/// Create the independent activity outputs used to test publication commits.
pub fn create_scope_output_fixture(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    crate::session::write_conn(session)
        .execute_batch("CREATE TABLE scope_outputs(activity TEXT PRIMARY KEY)")?;
    Ok(())
}

/// Publish one activity output through the caller's session or owner transaction.
pub fn record_scope_output(
    session: &(impl CaseWriteAccess + ?Sized),
    activity: &str,
) -> DbResult<()> {
    crate::session::write_conn(session)
        .execute("INSERT INTO scope_outputs(activity) VALUES(?1)", [activity])?;
    Ok(())
}

/// Read the committed activity outputs in a deterministic order.
pub fn scope_outputs(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<Vec<String>> {
    let mut statement = crate::session::read_conn(session)
        .prepare("SELECT activity FROM scope_outputs ORDER BY activity")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

/// Invoke a one-shot source retirement callback inside the next output insert trigger.
pub fn on_first_scope_output(
    session: &CaseWriteSession,
    callback: impl FnOnce() + Send + 'static,
) -> DbResult<()> {
    let connection = crate::session::write_conn(session);
    let callback = std::sync::Mutex::new(Some(callback));
    connection.create_scalar_function(
        "fixture_retire_source_on_output",
        0,
        rusqlite::functions::FunctionFlags::SQLITE_UTF8,
        move |_| {
            let callback = callback
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner())
                .take();
            if let Some(callback) = callback {
                callback();
            }
            Ok(0)
        },
    )?;
    connection.execute_batch(
        "CREATE TEMP TRIGGER fixture_retire_source_on_output
         BEFORE INSERT ON scope_outputs
         BEGIN SELECT fixture_retire_source_on_output(); END",
    )?;
    Ok(())
}

/// Create an output which a superseded failure publisher must leave ready.
pub fn create_state_output_fixture(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    crate::session::write_conn(session).execute_batch(
        "CREATE TABLE state_output(state TEXT NOT NULL);
         INSERT INTO state_output VALUES('ready')",
    )?;
    Ok(())
}

/// Attempt the obsolete failure-state write through the caller's owner transaction.
pub fn mark_state_output_failed(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    crate::session::write_conn(session).execute("UPDATE state_output SET state='failed'", [])?;
    Ok(())
}

/// Read the persisted failure fixture state after a rejected publication.
pub fn state_output(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<String> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT state FROM state_output",
        [],
        |row| row.get(0),
    )?)
}

/// Replace only the registered source path to simulate a binding change outside a scope.
pub fn replace_registered_source_path(
    session: &(impl CaseWriteAccess + ?Sized),
    source_id: &str,
    path: &Path,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "UPDATE data_sources SET source_path=?1 WHERE id=?2",
        rusqlite::params![path.to_string_lossy(), source_id],
    )?;
    Ok(())
}

/// Query categories observed while a source scope validates its case snapshot.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct ScopeQueryReads {
    pub table_reads: usize,
    pub revision_reads: usize,
    pub registration_reads: usize,
    pub data_version_reads: usize,
}

#[derive(Default)]
struct ScopeQueryCounters {
    tables: std::sync::atomic::AtomicUsize,
    revisions: std::sync::atomic::AtomicUsize,
    registrations: std::sync::atomic::AtomicUsize,
    data_versions: std::sync::atomic::AtomicUsize,
}

/// Collected case-snapshot reads without exposing a SQLite handle or authorizer hook.
#[derive(Clone, Default)]
pub struct CaseScopeQueryObserver(std::sync::Arc<ScopeQueryCounters>);

impl CaseScopeQueryObserver {
    pub fn take(&self) -> ScopeQueryReads {
        use std::sync::atomic::Ordering;

        ScopeQueryReads {
            table_reads: self.0.tables.swap(0, Ordering::AcqRel),
            revision_reads: self.0.revisions.swap(0, Ordering::AcqRel),
            registration_reads: self.0.registrations.swap(0, Ordering::AcqRel),
            data_version_reads: self.0.data_versions.swap(0, Ordering::AcqRel),
        }
    }
}

/// Observe only the semantic read categories used by source-scope cache validation.
pub fn attach_case_scope_query_observer(
    session: &mut crate::CaseReadSession,
) -> DbResult<CaseScopeQueryObserver> {
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
    use std::sync::atomic::Ordering;

    let observer = CaseScopeQueryObserver::default();
    let counters = std::sync::Arc::clone(&observer.0);
    session
        .test_connection_mut()
        .authorizer(Some(move |context: AuthContext<'_>| {
            match context.action {
                AuthAction::Read { table_name, .. } => {
                    counters.tables.fetch_add(1, Ordering::AcqRel);
                    match table_name {
                        "source_revisions" => {
                            counters.revisions.fetch_add(1, Ordering::AcqRel);
                        }
                        "data_sources" => {
                            counters.registrations.fetch_add(1, Ordering::AcqRel);
                        }
                        _ => {}
                    }
                }
                AuthAction::Pragma { pragma_name, .. }
                    if pragma_name.eq_ignore_ascii_case("data_version") =>
                {
                    counters.data_versions.fetch_add(1, Ordering::AcqRel);
                }
                _ => {}
            }
            Authorization::Allow
        }))?;
    Ok(observer)
}
