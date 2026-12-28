use crate::{CaseWriteAccess, CaseWriteSession, DbResult};
use domain::structure::RunOwner;
use rusqlite::{functions::FunctionFlags, params};

pub fn remove_activity_checkpoint(
    session: &(impl CaseWriteAccess + ?Sized),
    owner: &RunOwner,
    key: &str,
    receipt: &str,
) -> DbResult<usize> {
    Ok(crate::session::write_conn(session).execute("DELETE FROM structure_run_activity_checkpoints WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND work_key=?4 AND checkpoint_id=?5",params![owner.key.case_id,owner.key.run_id,owner.attempt_id,key,receipt])?)
}

pub fn attempt_activity_target_size_change(
    session: &(impl CaseWriteAccess + ?Sized),
    owner: &RunOwner,
    key: &str,
) -> DbResult<usize> {
    Ok(crate::session::write_conn(session).execute("UPDATE structure_run_activity_definitions SET definition_json=json_set(definition_json,'$.parameters.targetSize',1) WHERE case_id=?1 AND run_id=?2 AND work_key=?3",params![owner.key.case_id,owner.key.run_id,key])?)
}

pub fn remove_run_capability(
    session: &(impl CaseWriteAccess + ?Sized),
    owner: &RunOwner,
    capability: &str,
) -> DbResult<usize> {
    Ok(crate::session::write_conn(session).execute("DELETE FROM structure_run_capabilities WHERE case_id=?1 AND run_id=?2 AND attempt_id=?3 AND capability_id=?4",params![owner.key.case_id,owner.key.run_id,owner.attempt_id,capability])?)
}

pub fn conflict_storage_object(
    session: &(impl CaseWriteAccess + ?Sized),
    object: &str,
) -> DbResult<()> {
    crate::session::write_conn(session).execute(
        "UPDATE storage_objects SET identity_state='conflicted' WHERE id=?1",
        [object],
    )?;
    Ok(())
}

pub fn exit_before_projection_completion(session: &CaseWriteSession, code: i32) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    conn.create_scalar_function(
        "fixture_projection_process_exit",
        0,
        FunctionFlags::SQLITE_UTF8,
        move |_| -> rusqlite::Result<i64> { std::process::exit(code) },
    )?;
    conn.execute_batch("CREATE TEMP TRIGGER fixture_projection_process_exit BEFORE UPDATE ON lineage_projection_intents WHEN NEW.state='completed' BEGIN SELECT fixture_projection_process_exit(); END;")?;
    Ok(())
}

pub fn before_archive_registration(
    session: &CaseWriteSession,
    callback: impl Fn(String) + Send + 'static,
) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    conn.create_scalar_function(
        "fixture_before_archive_registration",
        1,
        FunctionFlags::SQLITE_UTF8,
        move |row| {
            callback(row.get(0)?);
            Ok(0i64)
        },
    )?;
    conn.execute_batch(
        "CREATE TEMP TRIGGER fixture_before_archive_registration BEFORE INSERT ON lineage_archives
         BEGIN SELECT fixture_before_archive_registration((SELECT json_extract(details, '$.storageKey')
             FROM forensic_ledger WHERE case_id=NEW.case_id AND sequence=NEW.ledger_sequence)); END;",
    )?;
    Ok(())
}

pub fn exit_on_window_success(
    session: &CaseWriteSession,
    ordinal: u64,
    code: i32,
    before_exit: impl Fn() + Send + 'static,
) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    conn.create_scalar_function(
        "fixture_window_process_exit",
        0,
        FunctionFlags::SQLITE_UTF8,
        move |_| -> rusqlite::Result<i64> {
            before_exit();
            std::process::exit(code)
        },
    )?;
    conn.execute_batch("CREATE TEMP TABLE fixture_completed_window_activities(count INTEGER NOT NULL,stop_at INTEGER NOT NULL); CREATE TEMP TRIGGER fixture_count_window_completions AFTER INSERT ON structure_run_events WHEN json_extract(NEW.event_json,'$.kind')='activity_state_changed' AND json_extract(NEW.event_json,'$.state')='succeeded' BEGIN UPDATE fixture_completed_window_activities SET count=count+1; SELECT fixture_window_process_exit() WHERE (SELECT count=stop_at FROM fixture_completed_window_activities); END;")?;
    conn.execute(
        "INSERT INTO fixture_completed_window_activities VALUES(0,?1)",
        [ordinal],
    )?;
    Ok(())
}

pub fn exit_after_parent_commit(session: &CaseWriteSession, view: &str, code: i32) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    conn.create_scalar_function(
        "fixture_parent_process_exit",
        0,
        FunctionFlags::SQLITE_UTF8,
        move |_| -> rusqlite::Result<i64> { std::process::exit(code) },
    )?;
    conn.execute_batch("CREATE TEMP TABLE fixture_interrupted_runtime_view(view_id TEXT NOT NULL); CREATE TEMP TRIGGER fixture_interrupt_after_parent_commit AFTER INSERT ON structure_run_events WHEN json_extract(NEW.event_json,'$.kind')='activity_state_changed' AND json_extract(NEW.event_json,'$.state')='running' AND EXISTS(SELECT 1 FROM structure_run_activity_definitions definition WHERE definition.case_id=NEW.case_id AND definition.run_id=NEW.run_id AND definition.work_key=NEW.work_key AND json_extract(definition.definition_json,'$.work.operationId')='complete-block-target' AND json_extract(definition.definition_json,'$.subject.selector.viewId')=(SELECT view_id FROM fixture_interrupted_runtime_view)) BEGIN SELECT fixture_parent_process_exit(); END;")?;
    conn.execute(
        "INSERT INTO fixture_interrupted_runtime_view VALUES (?1)",
        [view],
    )?;
    Ok(())
}

/// Run rejection checks while the owner already has an explicit transaction.
/// This fixture reproduces an invalid entry state that safe closure transactions cannot expose.
pub fn with_active_case_transaction<T, E>(
    session: &mut CaseWriteSession,
    operation: impl FnOnce(&mut CaseWriteSession) -> Result<T, E>,
) -> Result<T, E>
where
    E: From<crate::DbError>,
{
    crate::session::write_conn(session)
        .execute_batch("BEGIN IMMEDIATE")
        .map_err(crate::DbError::from)?;
    let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| operation(session)));
    let rollback = crate::session::write_conn(session)
        .execute_batch("ROLLBACK")
        .map_err(crate::DbError::from);
    match result {
        Ok(value) => {
            rollback?;
            value
        }
        Err(panic) => {
            let _ = rollback;
            std::panic::resume_unwind(panic)
        }
    }
}
