//! Schema and corruption probes for structure activity persistence contracts.

use crate::{CaseReadAccess, CaseWriteAccess, DbResult};

/// Verify activity migrations remain idempotent and expose only control fields.
pub fn assert_activity_control_schema(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    assert_eq!(crate::migrations::runner::run_all(conn)?, 0);
    let columns = conn
        .prepare("SELECT name FROM pragma_table_info('structure_activities')")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(
        columns,
        [
            "case_id",
            "run_id",
            "work_key",
            "attempt_id",
            "owner_id",
            "definition_sha256",
            "input_capability_ids_json",
            "target_id",
            "state",
            "output_receipt",
            "failure_json",
        ]
    );
    let foreign_key: (String, String, String) = conn.query_row(
        "SELECT \"table\", \"from\", on_delete FROM pragma_foreign_key_list('structure_activities')",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    assert_eq!(
        foreign_key,
        ("cases".into(), "case_id".into(), "CASCADE".into())
    );
    Ok(())
}

/// Verify namespace checkpoint migrations retain only last-page control fields.
pub fn assert_namespace_checkpoint_control_schema(
    session: &(impl CaseWriteAccess + ?Sized),
) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    assert_eq!(crate::migrations::runner::run_all(conn)?, 0);
    let columns = conn
        .prepare("SELECT name FROM pragma_table_info('structure_namespace_checkpoints')")?
        .query_map([], |row| row.get::<_, String>(0))?
        .collect::<Result<Vec<_>, _>>()?;
    assert_eq!(
        columns,
        [
            "case_id",
            "run_id",
            "target_id",
            "snapshot_id",
            "query_sha256",
            "ordering_id",
            "attempt_id",
            "owner_id",
            "next_page",
            "next_ordinal",
            "verified_objects",
            "next_cursor",
            "eof",
            "last_page_sha256",
            "output_receipt",
            "last_page_identity",
        ]
    );
    let foreign_key: (String, String, String) = conn.query_row(
        "SELECT \"table\", \"from\", on_delete
         FROM pragma_foreign_key_list('structure_namespace_checkpoints')",
        [],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
    )?;
    assert_eq!(
        foreign_key,
        ("cases".into(), "case_id".into(), "CASCADE".into())
    );
    Ok(())
}

/// Verify the database rejects activity identity changes and invalid state outcomes.
pub fn assert_activity_identity_and_transition_triggers(
    session: &(impl CaseWriteAccess + ?Sized),
) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    for statement in [
        "UPDATE structure_activities SET owner_id='other-owner'",
        "UPDATE structure_activities SET attempt_id='other-attempt'",
        "UPDATE structure_activities SET definition_sha256=printf('%064d',0)",
        "UPDATE structure_activities SET input_capability_ids_json='[\"different\"]'",
        "UPDATE structure_activities SET target_id='different-target'",
        "UPDATE structure_activities SET state='running'",
        "UPDATE structure_activities SET state='succeeded',output_receipt='receipt'",
        "UPDATE structure_activities SET state='cancelled',failure_json='{}'",
        "UPDATE structure_activities SET state='blocked',failure_json='{\"kind\":\"io_unavailable\"}'",
    ] {
        assert!(conn.execute(statement, []).is_err());
    }
    Ok(())
}

/// Attempt a pending activity insertion with a malformed input reference array.
pub fn assert_activity_rejects_input_references(
    session: &(impl CaseWriteAccess + ?Sized),
    inputs: &str,
) -> DbResult<()> {
    assert!(crate::session::write_conn(session)
        .execute(
            "INSERT INTO structure_activities (
                case_id,run_id,work_key,attempt_id,owner_id,definition_sha256,
                input_capability_ids_json,target_id,state
             ) VALUES('case-a','run-a','stable-work','attempt-a','owner-a',?1,?2,'target-a','pending')",
            rusqlite::params!["a".repeat(64), inputs],
        )
        .is_err());
    Ok(())
}

/// Verify a terminal activity cannot be reset for execution by a direct write.
pub fn assert_terminal_activity_rejects_restart(
    session: &(impl CaseWriteAccess + ?Sized),
) -> DbResult<()> {
    assert!(crate::session::write_conn(session)
        .execute(
            "UPDATE structure_activities SET state='ready',output_receipt=NULL,failure_json=NULL",
            [],
        )
        .is_err());
    Ok(())
}

/// Verify namespace checkpoint counters retain an exact eight-byte representation.
pub fn assert_namespace_checkpoint_ordinal_blob_storage(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<()> {
    let (kind, size): (String, i64) = crate::session::read_conn(session).query_row(
        "SELECT typeof(next_ordinal),length(next_ordinal) FROM structure_namespace_checkpoints",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?;
    assert_eq!((kind.as_str(), size), ("blob", 8));
    Ok(())
}

/// Verify checkpoint definition changes and invalid counter representations are rejected.
pub fn assert_namespace_checkpoint_identity_triggers(
    session: &(impl CaseWriteAccess + ?Sized),
) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    for statement in [
        "UPDATE structure_namespace_checkpoints SET snapshot_id='changed'",
        "UPDATE structure_namespace_checkpoints SET ordering_id='changed'",
        "UPDATE structure_namespace_checkpoints SET query_sha256=printf('%064d',0)",
        "UPDATE structure_namespace_checkpoints SET owner_id='changed'",
        "UPDATE structure_namespace_checkpoints SET attempt_id='changed'",
        "UPDATE structure_namespace_checkpoints SET next_page=1",
    ] {
        assert!(conn.execute(statement, []).is_err());
    }
    Ok(())
}

/// Verify a completed namespace checkpoint cannot restart its cursor and page number.
pub fn assert_namespace_checkpoint_rejects_eof_restart(
    session: &(impl CaseWriteAccess + ?Sized),
) -> DbResult<()> {
    assert!(crate::session::write_conn(session)
        .execute(
            "UPDATE structure_namespace_checkpoints SET eof=0,next_cursor='restart',
             next_page=X'0000000000000002'",
            [],
        )
        .is_err());
    Ok(())
}

/// Verify observation identity and its published state cannot be changed directly.
pub fn assert_observation_publication_is_immutable(
    session: &(impl CaseWriteAccess + ?Sized),
) -> DbResult<()> {
    let conn = crate::session::write_conn(session);
    assert!(conn
        .execute(
            "UPDATE structure_observations SET native_identity='changed'",
            [],
        )
        .is_err());
    assert!(conn
        .execute("UPDATE structure_observations SET state='pending'", [])
        .is_err());
    Ok(())
}

/// Verify the authorization digest of an existing intake ticket cannot be replaced.
pub fn assert_intake_authorization_is_immutable(
    session: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    ticket_id: &str,
) -> DbResult<()> {
    assert!(crate::session::write_conn(session)
        .execute(
            "UPDATE structure_intakes SET request_sha256=?1 WHERE case_id=?2 AND ticket_id=?3",
            rusqlite::params!["b".repeat(64), case_id, ticket_id],
        )
        .is_err());
    Ok(())
}

/// Retain the bounded wait used by simultaneous intake claim fixtures.
pub fn configure_intake_claim_contention(
    session: &(impl CaseWriteAccess + ?Sized),
) -> DbResult<()> {
    crate::session::write_conn(session).busy_timeout(std::time::Duration::from_secs(2))?;
    Ok(())
}

/// Classify the exact SQLite foreign-key constraint error for structure contract tests.
pub fn is_foreign_key_constraint(error: &crate::DbError) -> bool {
    matches!(
        error,
        crate::DbError::Sqlite(rusqlite::Error::SqliteFailure(code, _))
            if code.extended_code == rusqlite::ffi::SQLITE_CONSTRAINT_FOREIGNKEY
    )
}
