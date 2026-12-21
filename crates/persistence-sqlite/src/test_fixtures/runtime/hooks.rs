use crate::{CaseWriteSession, DbResult};
use rusqlite::functions::FunctionFlags;
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

/// A fault with a fixed trigger definition; callers cannot submit SQL or table names.
#[derive(Debug, Clone, Copy)]
pub enum RuntimeFault {
    InvestigationWrite,
    ProjectionPageWrite,
    BindingProgressWrite,
    SecondFactGroupWrite,
    PageProgressCommit,
    CanonicalPageWrite,
    ConsumerBeforeCanonical,
}

pub fn set_runtime_fault(
    session: &CaseWriteSession,
    fault: RuntimeFault,
    enabled: bool,
) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    let (drop_sql, create_sql) = match fault {
        RuntimeFault::InvestigationWrite => (
            "DROP TRIGGER IF EXISTS reject_investigation; DROP TRIGGER IF EXISTS reject_investigation_archive",
            "CREATE TRIGGER reject_investigation BEFORE INSERT ON analysis_object_links BEGIN SELECT RAISE(ABORT,'investigation unavailable'); END;
             CREATE TRIGGER reject_investigation_archive BEFORE INSERT ON lineage_investigation_archives BEGIN SELECT RAISE(ABORT,'investigation unavailable'); END;"
        ),
        RuntimeFault::ProjectionPageWrite => ("DROP TRIGGER IF EXISTS temp.reject_projection_page", "CREATE TEMP TRIGGER reject_projection_page BEFORE INSERT ON execution_evidence_links BEGIN SELECT RAISE(ABORT,'projection page unavailable'); END;"),
        RuntimeFault::BindingProgressWrite => ("DROP TRIGGER IF EXISTS temp.reject_binding_progress", "CREATE TEMP TRIGGER reject_binding_progress BEFORE INSERT ON structure_run_binding_progress BEGIN SELECT RAISE(ABORT,'binding progress rejected'); END;"),
        RuntimeFault::SecondFactGroupWrite => ("DROP TRIGGER IF EXISTS temp.fail_second_group", "CREATE TEMP TRIGGER fail_second_group BEFORE INSERT ON provenance_assertion_versions WHEN (SELECT COUNT(*) FROM provenance_assertion_versions)>=20 BEGIN SELECT RAISE(ABORT,'injected group 1 write failure'); END;"),
        RuntimeFault::PageProgressCommit => ("DROP TRIGGER IF EXISTS temp.fail_page_commit", "CREATE TEMP TRIGGER fail_page_commit BEFORE UPDATE ON lineage_projection_intents WHEN NEW.completed_items>=1 BEGIN SELECT RAISE(ABORT,'injected commit failure'); END;"),
        RuntimeFault::CanonicalPageWrite => ("DROP TRIGGER IF EXISTS temp.reject_canonical_page", "CREATE TEMP TRIGGER reject_canonical_page BEFORE INSERT ON execution_evidence_links WHEN EXISTS(SELECT 1 FROM provenance_assertion_versions version WHERE version.case_id=NEW.case_id AND version.version_id=json_extract(NEW.link_json,'$.subject.identity.versionId') AND json_extract(version.version_json,'$.definition.predicate')<>'sealed-native-execution-facts') BEGIN SELECT RAISE(ABORT,'canonical page unavailable'); END;"),
        RuntimeFault::ConsumerBeforeCanonical => ("DROP TRIGGER IF EXISTS temp.require_canonical_before_consumer", "CREATE TEMP TRIGGER require_canonical_before_consumer BEFORE UPDATE OF state ON structure_activities WHEN NEW.state='running' AND EXISTS(SELECT 1 FROM lineage_projection_intents WHERE state<>'completed') BEGIN SELECT RAISE(ABORT,'consumer started before canonical publication'); END;"),
    };
    conn.execute_batch(drop_sql)?;
    if enabled {
        conn.execute_batch(create_sql)?;
    }
    Ok(())
}

pub fn observe_commits(session: &mut CaseWriteSession, count: Arc<AtomicUsize>) -> DbResult<()> {
    session.test_connection_mut().commit_hook(Some(move || {
        count.fetch_add(1, Ordering::SeqCst);
        false
    }))?;
    Ok(())
}

pub fn observe_assertion_inserts(
    session: &mut CaseWriteSession,
    mut callback: impl FnMut() + Send + 'static,
) -> DbResult<()> {
    session.test_connection_mut().update_hook(Some(
        move |action: rusqlite::hooks::Action, _: &str, table: &str, _: i64| {
            if action == rusqlite::hooks::Action::SQLITE_INSERT
                && table == "provenance_assertion_versions"
            {
                callback();
            }
        },
    ))?;
    Ok(())
}

pub fn clear_assertion_insert_observer(session: &mut CaseWriteSession) -> DbResult<()> {
    session
        .test_connection_mut()
        .update_hook(None::<fn(rusqlite::hooks::Action, &str, &str, i64)>)?;
    Ok(())
}

pub fn after_activity_success(
    session: &CaseWriteSession,
    callback: impl Fn(String) -> DbResult<()> + Send + 'static,
) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    conn.create_scalar_function(
        "fixture_activity_success",
        1,
        FunctionFlags::SQLITE_UTF8,
        move |context| {
            callback(context.get(0)?)
                .map_err(|error| rusqlite::Error::UserFunctionError(Box::new(error)))?;
            Ok(0i64)
        },
    )?;
    conn.execute_batch("CREATE TEMP TRIGGER fixture_activity_success AFTER UPDATE OF state ON structure_activities WHEN NEW.state='succeeded' BEGIN SELECT fixture_activity_success(NEW.work_key); END;")?;
    Ok(())
}

pub fn before_collection_execution(
    session: &CaseWriteSession,
    callback: impl Fn() + Send + 'static,
) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    conn.create_scalar_function(
        "fixture_collection_execution",
        0,
        FunctionFlags::SQLITE_UTF8,
        move |_| {
            callback();
            Ok(0i64)
        },
    )?;
    conn.execute_batch("CREATE TEMP TRIGGER fixture_collection_execution AFTER UPDATE OF state ON structure_activities WHEN NEW.state='running' AND EXISTS(SELECT 1 FROM structure_run_activity_definitions WHERE work_key=NEW.work_key AND json_extract(definition_json,'$.work.operationId')='bind-native-members') BEGIN SELECT fixture_collection_execution(); END;")?;
    Ok(())
}

pub fn interrupt_owner_after_receipt_insert(
    session: &CaseWriteSession,
    callback: impl Fn() + Send + 'static,
) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    conn.create_scalar_function(
        "fixture_interrupt_receipt_owner",
        0,
        FunctionFlags::SQLITE_UTF8,
        move |_| {
            callback();
            Ok(0i64)
        },
    )?;
    conn.execute_batch("CREATE TEMP TRIGGER fixture_interrupt_receipt_owner AFTER INSERT ON structure_receipt_runs BEGIN UPDATE structure_runs SET state='interrupted' WHERE case_id=NEW.case_id AND run_id=NEW.run_id AND current_attempt_id=NEW.attempt_id AND owner_id=NEW.owner_id; UPDATE structure_run_attempts SET state='interrupted' WHERE case_id=NEW.case_id AND run_id=NEW.run_id AND attempt_id=NEW.attempt_id AND owner_id=NEW.owner_id; SELECT fixture_interrupt_receipt_owner(); END;")?;
    Ok(())
}

pub fn after_retired_target(
    session: &CaseWriteSession,
    view: &str,
    callback: impl Fn() + Send + 'static,
) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    conn.create_scalar_function(
        "fixture_retired_target",
        0,
        FunctionFlags::SQLITE_UTF8,
        move |_| {
            callback();
            Ok(0i64)
        },
    )?;
    conn.execute_batch("CREATE TEMP TABLE fixture_retired_source_view(view_id TEXT NOT NULL); CREATE TEMP TRIGGER fixture_retired_target AFTER INSERT ON structure_run_events WHEN json_extract(NEW.event_json,'$.kind')='activity_state_changed' AND json_extract(NEW.event_json,'$.state')='running' AND EXISTS(SELECT 1 FROM structure_run_activity_definitions definition WHERE definition.case_id=NEW.case_id AND definition.run_id=NEW.run_id AND definition.work_key=NEW.work_key AND json_extract(definition.definition_json,'$.work.operationId')='verify-captured-range' AND json_extract(definition.definition_json,'$.subject.selector.viewId')=(SELECT view_id FROM fixture_retired_source_view)) AND EXISTS(SELECT 1 FROM structure_run_activity_checkpoints checkpoint JOIN structure_run_activity_definitions definition ON definition.case_id=checkpoint.case_id AND definition.run_id=checkpoint.run_id AND definition.work_key=checkpoint.work_key WHERE checkpoint.case_id=NEW.case_id AND checkpoint.run_id=NEW.run_id AND checkpoint.checkpoint_id LIKE 'window:%' AND json_array_length(checkpoint.checkpoint_json,'$.targets')>0 AND json_extract(definition.definition_json,'$.subject.selector.viewId')=(SELECT view_id FROM fixture_retired_source_view)) BEGIN SELECT fixture_retired_target(); END;")?;
    conn.execute(
        "INSERT INTO fixture_retired_source_view VALUES (?1)",
        [view],
    )?;
    Ok(())
}

/// Invoke a callback only when the runtime prepares a receipt read after the given success count.
pub fn on_completed_receipt_read(
    session: &mut CaseWriteSession,
    observer: crate::CaseReadSession,
    completed: u64,
    mut callback: impl FnMut() + Send + 'static,
) -> DbResult<()> {
    session.test_connection_mut().authorizer(Some(
        move |context: rusqlite::hooks::AuthContext<'_>| {
            if matches!(
                context.action,
                rusqlite::hooks::AuthAction::Read {
                    table_name: "structure_activities",
                    column_name: "output_receipt"
                }
            ) && super::completed_activity_count(&observer)
                .expect("completed activity observation")
                == completed
            {
                callback();
            }
            rusqlite::hooks::Authorization::Allow
        },
    ))?;
    Ok(())
}

pub fn clear_receipt_read_observer(session: &mut CaseWriteSession) -> DbResult<()> {
    session.test_connection_mut().authorizer(
        None::<fn(rusqlite::hooks::AuthContext<'_>) -> rusqlite::hooks::Authorization>,
    )?;
    Ok(())
}

pub fn is_commit_rejected(error: &crate::DbError) -> bool {
    matches!(error, crate::DbError::SourceRevisionChanged)
        || matches!(error,crate::DbError::Sqlite(rusqlite::Error::SqliteFailure(code,_)) if code.extended_code==rusqlite::ffi::SQLITE_CONSTRAINT_COMMITHOOK)
}

pub fn is_constraint_failure(error: &crate::DbError) -> bool {
    matches!(error,crate::DbError::Sqlite(rusqlite::Error::SqliteFailure(code,_)) if code.code==rusqlite::ErrorCode::ConstraintViolation)
}
