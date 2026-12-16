//! Named lifecycle, integrity, and publication fixture scenarios.
use crate::{CaseReadAccess, CaseWriteAccess, DbResult};

pub fn register_examined_case(
    session: &(impl CaseWriteAccess + ?Sized),
    id: &str,
    name: &str,
    number: &str,
) -> DbResult<()> {
    crate::repositories::case_repo::CaseRepo::new(session)
        .create(&domain::CaseMeta {
            id: domain::CaseId(id.into()),
            name: name.into(),
            number: Some(number.into()),
            examiner: Some("qa".into()),
            notes: None,
            created_at: chrono::Utc::now(),
            updated_at: chrono::Utc::now(),
        })
        .map(|_| ())
}

pub fn set_case_notes(
    session: &(impl CaseWriteAccess + ?Sized),
    id: &domain::CaseId,
    notes: &str,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "UPDATE cases SET notes=?2 WHERE id=?1",
        rusqlite::params![id.0, notes],
    )?;
    Ok(())
}

pub fn ready_source(
    session: &(impl CaseWriteAccess + ?Sized),
    id: &domain::DataSourceId,
    platform: domain::DataSourcePlatform,
) -> DbResult<()> {
    let platform = match platform {
        domain::DataSourcePlatform::Windows => "windows",
        domain::DataSourcePlatform::Linux => "linux",
        domain::DataSourcePlatform::Android => "android",
        domain::DataSourcePlatform::Unknown => "unknown",
    };
    crate::session::write_conn(session).execute(
        "UPDATE data_sources SET import_state='ready',platform=?2 WHERE id=?1",
        rusqlite::params![id.0, platform],
    )?;
    Ok(())
}

pub fn reject_projection_confirmation(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    crate::session::write_conn(session).execute_batch(
        "CREATE TRIGGER reject_projection_confirmation BEFORE UPDATE ON structure_followup_projections
         BEGIN SELECT RAISE(ABORT,'confirmation rejected'); END;",
    )?;
    Ok(())
}

pub fn tamper_first_ledger_details(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "UPDATE forensic_ledger SET details='changed' WHERE sequence=1",
        [],
    )?;
    Ok(())
}

pub fn change_unrelated_ledger_schema(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    crate::session::write_conn(session)
        .execute_batch("CREATE TABLE ledger_observation_test(id INTEGER PRIMARY KEY)")?;
    Ok(())
}

pub fn observe_ledger_page_work(
    session: &mut crate::CaseReadSession,
) -> DbResult<std::sync::Arc<std::sync::atomic::AtomicUsize>> {
    let count = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let observed = count.clone();
    session.test_connection_mut().progress_handler(
        1,
        Some(move || {
            observed.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            false
        }),
    )?;
    Ok(count)
}

pub fn case_reader_is_read_only(session: &crate::CaseReadSession) -> DbResult<bool> {
    Ok(crate::session::read_conn(session).is_readonly("main")?)
}

pub fn prepare_publication_output(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    crate::session::write_conn(session)
        .execute_batch("CREATE TABLE fixture_publication_output(id INTEGER PRIMARY KEY)")?;
    Ok(())
}

pub fn insert_publication_output(
    session: &(impl CaseWriteAccess + ?Sized),
    id: i64,
) -> DbResult<()> {
    crate::session::write_conn(session)
        .execute("INSERT INTO fixture_publication_output VALUES(?1)", [id])?;
    Ok(())
}

pub fn publication_output_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT count(*) FROM fixture_publication_output",
        [],
        |row| row.get(0),
    )?)
}

pub fn on_publication_output_insert(
    session: &(impl CaseWriteAccess + ?Sized),
    callback: impl FnMut() + Send + 'static,
) -> DbResult<()> {
    let callback = std::sync::Mutex::new(callback);
    let connection = crate::session::write_conn(session);
    connection.create_scalar_function(
        "fixture_retire_source",
        0,
        rusqlite::functions::FunctionFlags::SQLITE_UTF8,
        move |_| {
            let mut callback = callback.lock().map_err(|_| {
                rusqlite::Error::UserFunctionError(Box::new(std::io::Error::other(
                    "publication callback lock poisoned",
                )))
            })?;
            callback();
            Ok(0i64)
        },
    )?;
    connection.execute_batch("CREATE TRIGGER fixture_retire BEFORE INSERT ON fixture_publication_output BEGIN SELECT fixture_retire_source(); END")?;
    Ok(())
}

pub fn prepare_ready_publication_output(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    crate::session::write_conn(session).execute_batch("CREATE TABLE fixture_publication_state(state TEXT); INSERT INTO fixture_publication_state VALUES('ready')")?;
    Ok(())
}

pub fn fail_publication_output(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    crate::session::write_conn(session)
        .execute("UPDATE fixture_publication_state SET state='failed'", [])?;
    Ok(())
}

pub fn publication_output_is_ready(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<bool> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT state='ready' FROM fixture_publication_state",
        [],
        |row| row.get(0),
    )?)
}

/// Count forbidden case-local detail tables and source-local graph rows after native import.
pub fn legacy_import_storage_counts(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<[u64; 3]> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT (SELECT count(*) FROM sqlite_master WHERE type='table' AND name='file_entries'), (SELECT count(*) FROM sqlite_master WHERE type='table' AND name='timeline_events'), (SELECT count(*) FROM graph_nodes)",
        [], |row| Ok([row.get(0)?, row.get(1)?, row.get(2)?]),
    )?)
}

pub fn search_step_params(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<Vec<String>> {
    let mut statement = crate::session::read_conn(session)
        .prepare("SELECT params_json FROM investigation_steps WHERE step_kind='search'")?;
    let rows = statement.query_map([], |row| row.get(0))?;
    rows.collect::<Result<_, _>>().map_err(Into::into)
}

/// Count registered plugin jobs and structure runs before rejecting stale capture requests.
pub fn plugin_registration_counts(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<(u64, u64)> {
    Ok(crate::session::read_conn(session).query_row(
        "SELECT (SELECT count(*) FROM jobs), (SELECT count(*) FROM structure_runs)",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}
