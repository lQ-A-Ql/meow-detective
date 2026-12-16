//! Semantic storage observations and failures for structure-run control tests.

use domain::{
    structure::{RunKey, RunOwner},
    DataSourceId, DataSourcePlatform,
};
use rusqlite::params;

use crate::{
    session::{read_conn, write_conn},
    CaseReadAccess, CaseWriteAccess, DbResult,
};

pub fn receipt_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(
        read_conn(session).query_row("SELECT COUNT(*) FROM structure_receipts", [], |row| {
            row.get(0)
        })?,
    )
}

pub fn activity_definition_count(
    session: &(impl CaseReadAccess + ?Sized),
    key: &RunKey,
) -> DbResult<u64> {
    Ok(read_conn(session).query_row(
        "SELECT COUNT(*) FROM structure_run_activity_definitions WHERE case_id=?1 AND run_id=?2",
        params![key.case_id, key.run_id],
        |row| row.get(0),
    )?)
}

pub fn case_activity_count(
    session: &(impl CaseReadAccess + ?Sized),
    case_id: &str,
) -> DbResult<u64> {
    Ok(read_conn(session).query_row(
        "SELECT COUNT(*) FROM structure_activities WHERE case_id=?1",
        [case_id],
        |row| row.get(0),
    )?)
}

/// Preserve exact serialized receipt bodies across an interrupted confirmation retry.
pub fn saved_receipt_bodies(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<Vec<(String, String)>> {
    let mut statement = read_conn(session).prepare(
        "SELECT receipt_id,receipt_json FROM structure_receipt_bodies ORDER BY receipt_id",
    )?;
    let rows = statement.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn set_confirmation_interrupted(
    session: &(impl CaseWriteAccess + ?Sized),
    enabled: bool,
) -> DbResult<()> {
    let conn = write_conn(session);
    conn.execute_batch("DROP TRIGGER IF EXISTS interrupt_confirmation")?;
    if enabled {
        conn.execute_batch(
            "CREATE TRIGGER interrupt_confirmation BEFORE INSERT ON structure_run_events
             WHEN json_extract(NEW.event_json,'$.kind')='goal_result_recorded'
             BEGIN SELECT RAISE(ABORT,'confirmation interrupted'); END;",
        )?;
    }
    Ok(())
}

pub fn incomplete_processing_count(
    session: &(impl CaseReadAccess + ?Sized),
    owner: &RunOwner,
) -> DbResult<u64> {
    Ok(read_conn(session).query_row(
        "SELECT COUNT(*) FROM structure_run_activity_links AS link
         JOIN structure_activities AS activity ON activity.case_id=link.case_id
            AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
         JOIN structure_run_activity_definitions AS definition ON definition.case_id=link.case_id
            AND definition.run_id=link.run_id AND definition.work_key=link.work_key
         JOIN structure_run_activity_checkpoints AS checkpoint ON checkpoint.case_id=link.case_id
            AND checkpoint.run_id=link.run_id AND checkpoint.attempt_id=link.attempt_id
            AND checkpoint.work_key=link.work_key AND checkpoint.checkpoint_id=activity.output_receipt
         WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
            AND activity.state='succeeded'
            AND json_extract(definition.definition_json,'$.work.adapterId')='native-processing'
            AND json_type(checkpoint.checkpoint_json,'$.processingComplete')='false'",
        params![owner.key.case_id,owner.key.run_id,owner.attempt_id], |row| row.get(0),
    )?)
}

pub fn processing_outcomes(
    session: &(impl CaseReadAccess + ?Sized),
    owner: &RunOwner,
) -> DbResult<Vec<(String, String, Option<String>)>> {
    let mut statement = read_conn(session).prepare(
        "SELECT json_extract(definition.definition_json,'$.work.operationId'),
                activity.state,activity.failure_json
         FROM structure_run_activity_links AS link
         JOIN structure_activities AS activity ON activity.case_id=link.case_id
            AND activity.run_id=link.activity_run_id AND activity.work_key=link.work_key
         JOIN structure_run_activity_definitions AS definition ON definition.case_id=link.case_id
            AND definition.run_id=link.run_id AND definition.work_key=link.work_key
         WHERE link.case_id=?1 AND link.run_id=?2 AND link.attempt_id=?3
            AND json_extract(definition.definition_json,'$.work.adapterId')='native-processing'
         ORDER BY link.event_sequence",
    )?;
    let rows = statement.query_map(
        params![owner.key.case_id, owner.key.run_id, owner.attempt_id],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    Ok(rows.collect::<Result<Vec<_>, _>>()?)
}

pub fn set_source_platform(
    session: &(impl CaseWriteAccess + ?Sized),
    ids: &[DataSourceId],
    platform: DataSourcePlatform,
) -> DbResult<()> {
    for id in ids {
        write_conn(session).execute(
            "UPDATE data_sources SET platform=?1 WHERE id=?2",
            params![platform.as_storage_str(), id.0],
        )?;
    }
    Ok(())
}

/// Run one side effect as the selected probe activity starts, before it opens evidence.
pub fn before_selected_probe_open(
    session: &(impl CaseWriteAccess + ?Sized),
    source_id: &DataSourceId,
    callback: impl FnMut() + Send + 'static,
) -> DbResult<()> {
    let conn = write_conn(session);
    let callback = std::sync::Mutex::new(callback);
    conn.create_scalar_function(
        "remove_selected_probe_input",
        0,
        rusqlite::functions::FunctionFlags::SQLITE_UTF8,
        move |_| {
            let mut callback = callback.lock().map_err(|error| {
                rusqlite::Error::UserFunctionError(Box::new(std::io::Error::other(
                    error.to_string(),
                )))
            })?;
            callback();
            Ok(0i64)
        },
    )?;
    conn.execute_batch("CREATE TEMP TABLE selected_input_removed(value INTEGER);
        CREATE TEMP TABLE selected_probe_input(source_id TEXT);
        CREATE TEMP TRIGGER remove_probe_before_open
        AFTER UPDATE OF state ON structure_activities WHEN NEW.state='running'
        AND NOT EXISTS(SELECT 1 FROM selected_input_removed)
        AND EXISTS(SELECT 1 FROM structure_run_activity_definitions WHERE work_key=NEW.work_key
            AND (json_extract(definition_json,'$.subject.capture.source.sourceId')=(SELECT source_id FROM selected_probe_input)
                OR json_extract(definition_json,'$.parameters.source.sourceId')=(SELECT source_id FROM selected_probe_input)))
        BEGIN INSERT INTO selected_input_removed VALUES(1); SELECT remove_selected_probe_input(); END;")?;
    conn.execute(
        "INSERT INTO selected_probe_input VALUES(?1)",
        [&source_id.0],
    )?;
    Ok(())
}
