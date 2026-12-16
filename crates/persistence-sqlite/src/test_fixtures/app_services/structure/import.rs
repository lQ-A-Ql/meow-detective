//! Semantic observations and injected failures for structure import contracts.

use crate::{
    session::{read_conn, write_conn},
    CaseReadAccess, CaseWriteAccess, DbResult,
};
use rusqlite::params;

pub fn authorized_import_counts(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<(u64, u64, u64, u64)> {
    Ok(read_conn(session).query_row(
        "SELECT (SELECT COUNT(*) FROM jobs),(SELECT COUNT(*) FROM structure_intakes),
         (SELECT COUNT(*) FROM structure_runs),(SELECT COUNT(*) FROM structure_request_bindings)",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?)
}

pub fn unpublished_input_counts(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<(u64, u64, u64)> {
    Ok(read_conn(session).query_row(
        "SELECT (SELECT COUNT(*) FROM data_sources),(SELECT COUNT(*) FROM source_revisions),
         (SELECT COUNT(*) FROM structure_receipt_bodies)",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?)
}

pub fn import_set_outcome(
    session: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
    set_id: &str,
) -> DbResult<(String, u32, u32, Option<String>)> {
    Ok(read_conn(session).query_row(
        "SELECT import_state,ready_count,failed_count,last_error FROM linux_import_sets WHERE id=?1 AND case_id=?2",
        params![set_id,case_id],|row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?)),
    )?)
}

pub fn reject_run_completion(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    write_conn(session).execute_batch(
        "CREATE TEMP TRIGGER reject_import_run_completion BEFORE UPDATE OF state ON structure_runs
         WHEN NEW.state IN ('succeeded','partial')
         BEGIN SELECT RAISE(ABORT,'actual finalization storage failure'); END;",
    )?;
    Ok(())
}

pub fn reject_job_completion(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    write_conn(session).execute_batch(
        "CREATE TEMP TRIGGER reject_import_job_completion BEFORE UPDATE OF status ON jobs WHEN NEW.status='completed'
         BEGIN SELECT RAISE(ABORT,'actual job projection storage failure'); END;",
    )?;
    Ok(())
}

/// Observe a completed timeline output and run a semantic side effect after its commit.
pub fn observe_committed_timeline_output(
    session: &mut crate::CaseWriteSession,
    selected_source: &str,
    published: impl FnMut(String, String) + Send + 'static,
    mut committed: impl FnMut() + Send + 'static,
) -> DbResult<()> {
    let selected = selected_source.to_owned();
    let conn = session.test_connection_mut();
    let published = std::sync::Mutex::new(published);
    conn.create_scalar_function(
        "queue_outcome_source_revocation",
        3,
        rusqlite::functions::FunctionFlags::SQLITE_UTF8,
        move |context| {
            if context.get::<String>(2)? == selected {
                let mut published = published.lock().map_err(|error| {
                    rusqlite::Error::UserFunctionError(Box::new(std::io::Error::other(
                        error.to_string(),
                    )))
                })?;
                published(context.get(0)?, context.get(1)?);
            }
            Ok(0i64)
        },
    )?;
    conn.execute_batch(
        "CREATE TEMP TRIGGER revoke_published_timeline
         AFTER UPDATE OF state ON structure_activities WHEN NEW.state='succeeded'
         BEGIN SELECT queue_outcome_source_revocation(NEW.work_key,NEW.output_receipt,
             json_extract(definition.definition_json,'$.subject.capture.source.sourceId'))
         FROM structure_run_activity_links AS link
         JOIN structure_run_activity_definitions AS definition ON definition.case_id=link.case_id
             AND definition.run_id=link.run_id AND definition.work_key=link.work_key
         WHERE link.case_id=NEW.case_id AND link.activity_run_id=NEW.run_id AND link.work_key=NEW.work_key
             AND json_extract(definition.definition_json,'$.work.adapterId')='native-processing'
             AND json_extract(definition.definition_json,'$.work.operationId')='process-timeline'; END;",
    )?;
    conn.wal_hook(Some(move |_: &mut rusqlite::hooks::Wal, _| {
        committed();
        Ok(())
    }))?;
    Ok(())
}

pub fn clear_timeline_output_observer(session: &mut crate::CaseWriteSession) -> DbResult<()> {
    let conn = session.test_connection_mut();
    conn.wal_hook(None::<fn(&mut rusqlite::hooks::Wal, i32) -> rusqlite::Result<()>>)?;
    conn.execute_batch("DROP TRIGGER revoke_published_timeline")?;
    conn.remove_function("queue_outcome_source_revocation", 3)?;
    Ok(())
}

/// Preserve the manifest handoff exactly as it was left by a terminated import process.
pub fn manifest_handoffs(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<Vec<(String, String)>> {
    let mut statement = read_conn(session)
        .prepare("SELECT import_set_id,status FROM structure_import_manifest_handoffs")?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn import_set_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(
        read_conn(session).query_row("SELECT COUNT(*) FROM linux_import_sets", [], |row| {
            row.get(0)
        })?,
    )
}

/// Terminate a subprocess just before its import request binding is inserted.
pub fn exit_before_import_request_binding(
    session: &(impl CaseWriteAccess + ?Sized),
    exit_code: i32,
) -> DbResult<()> {
    let conn = write_conn(session);
    conn.create_scalar_function(
        "end_import_submission",
        0,
        rusqlite::functions::FunctionFlags::SQLITE_UTF8,
        move |_| -> rusqlite::Result<i64> { std::process::exit(exit_code) },
    )?;
    conn.execute_batch(
        "CREATE TEMP TRIGGER stop_import BEFORE INSERT ON structure_request_bindings
        BEGIN SELECT end_import_submission(); END;",
    )?;
    Ok(())
}

pub fn single_imported_source(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<(domain::DataSourceId, String)> {
    let (id, state) =
        read_conn(session).query_row("SELECT id,import_state FROM data_sources", [], |row| {
            Ok((row.get::<_, String>(0)?, row.get(1)?))
        })?;
    Ok((domain::DataSourceId(id), state))
}

pub fn import_source_operation_states(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<(String, String)> {
    Ok(read_conn(session).query_row(
        "SELECT import_state,state FROM data_sources
         JOIN storage_operations ON storage_operations.source_id=data_sources.id",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

/// Open a query-only writer to preserve the import cancellation I/O-error contract.
pub fn open_read_only_import_cancellation_case(
    path: &std::path::Path,
) -> DbResult<crate::CaseWriteSession> {
    let session = crate::CaseWriteSession::open_existing(path)?;
    write_conn(&session).pragma_update(None, "query_only", true)?;
    Ok(session)
}
