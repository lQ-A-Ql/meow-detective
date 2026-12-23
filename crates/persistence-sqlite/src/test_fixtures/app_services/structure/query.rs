//! Named malformed records and read-only observations for structure query contracts.

use crate::repositories::{
    structure_activity_repo::StructureActivityRepo,
    structure_run_repo::{RunActivity, RunEvent, StructureRunRepo},
};
use crate::{
    session::{read_conn, write_conn},
    CaseReadAccess, CaseWriteAccess, CaseWriteSession, DbError, DbResult,
};
use domain::structure::{canonical_identity_digest, ActivityState, RunOwner};
use rusqlite::params;
use serde_json::Value;

pub fn remove_run_event_storage(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    write_conn(session).execute_batch("DROP TABLE structure_run_events")?;
    Ok(())
}

pub fn remove_source_revisions_storage(session: &(impl CaseWriteAccess + ?Sized)) -> DbResult<()> {
    write_conn(session).execute_batch("DROP TABLE source_revisions")?;
    Ok(())
}

pub fn set_activity_confirmation_unchecked(
    session: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    activity_run_id: &str,
    state: &str,
    output_receipt: Option<&str>,
) -> DbResult<()> {
    let conn = write_conn(session);
    conn.execute_batch("DROP TRIGGER IF EXISTS structure_activity_state_transition;")?;
    let changed = conn.execute(
        "UPDATE structure_activities SET state=?1, output_receipt=?2 WHERE case_id=?3 AND run_id=?4",
        params![state, output_receipt, case_id, activity_run_id],
    )?;
    assert_eq!(changed, 1, "expected exactly one structure_activities row");
    Ok(())
}

pub fn corrupt_receipt_policy_version(
    session: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    receipt_id: &str,
    policy_version: &str,
) -> DbResult<()> {
    let conn = write_conn(session);
    let raw: String = conn.query_row(
        "SELECT receipt_json FROM structure_receipt_bodies WHERE case_id=?1 AND receipt_id=?2",
        params![case_id, receipt_id],
        |row| row.get(0),
    )?;
    let mut json: Value =
        serde_json::from_str(&raw).map_err(|error| DbError::System(error.to_string()))?;
    json["receipt"]["policyVersion"] = Value::String(policy_version.to_string());
    let updated =
        serde_json::to_string(&json).map_err(|error| DbError::System(error.to_string()))?;
    conn.execute_batch("DROP TRIGGER IF EXISTS structure_receipt_no_update;")?;
    conn.execute(
        "UPDATE structure_receipt_bodies SET receipt_json=?1 WHERE case_id=?2 AND receipt_id=?3",
        params![updated, case_id, receipt_id],
    )?;
    Ok(())
}

pub fn corrupt_lineage_snapshot_anchor(
    session: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
    sequence: u64,
) -> DbResult<()> {
    write_conn(session).execute(
        "UPDATE forensic_ledger SET entry_hash=?1 WHERE case_id=?2 AND sequence=?3",
        params!["0".repeat(64), case_id, sequence],
    )?;
    Ok(())
}

pub fn lineage_publication_counts(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<(u64, u64)> {
    Ok(read_conn(session).query_row(
        "SELECT (SELECT COUNT(*) FROM forensic_ledger),(SELECT COUNT(*) FROM lineage_projection_intents)",
        [], |row| Ok((row.get(0)?,row.get(1)?)),
    )?)
}

/// Confirm the standalone query session rejects an attempted case mutation.
pub fn assert_case_notes_write_rejected(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<()> {
    let conn = read_conn(session);
    let query_only: u32 = conn.pragma_query_value(None, "query_only", |row| row.get(0))?;
    assert_eq!(query_only, 1);
    assert!(conn
        .execute("UPDATE cases SET notes='forbidden'", [])
        .is_err());
    Ok(())
}

/// Publish an internally linked but schema-invalid activity to exercise query decoding.
pub fn insert_malformed_activity_definition(
    session: &mut CaseWriteSession,
    owner: &RunOwner,
    original: &RunActivity,
    definition: &Value,
) -> DbResult<()> {
    let mut record = original.registration.activity.clone();
    record.run_id = owner
        .activity_run_id()
        .map_err(|error| DbError::System(error.to_string()))?;
    record.attempt_id = owner.attempt_id.clone();
    record.owner_id = owner.owner_id.clone();
    record.definition_sha256 =
        canonical_identity_digest("structure-activity-definition-v1", definition)
            .map_err(|error| DbError::System(error.to_string()))?;
    record.state = ActivityState::Pending;
    record.output_receipt = None;
    record.failure = None;
    session.with_immediate_tx::<_,DbError>(|transaction| {
        StructureActivityRepo::new(&*transaction).insert_pending(&record)
            .map_err(|error|DbError::System(error.to_string()))?;
        let conn=write_conn(transaction);
        conn.execute("INSERT INTO structure_run_activity_definitions(
            case_id,run_id,work_key,definition_sha256,definition_json) VALUES(?1,?2,?3,?4,?5)",
            params![owner.key.case_id,owner.key.run_id,record.work_key,record.definition_sha256,
                serde_json::to_string(definition).map_err(|error|DbError::System(error.to_string()))?])?;
        let previous=StructureRunRepo::new(&*transaction).get(&owner.key)
            .map_err(|error|DbError::System(error.to_string()))?.expect("fixture run").event_sequence;
        let sequence=previous+1;
        let event=RunEvent::ActivityRegistered{work_key:record.work_key.clone()};
        let conn=write_conn(transaction);
        assert_eq!(conn.execute("UPDATE structure_runs SET event_sequence=?5
            WHERE case_id=?1 AND run_id=?2 AND current_attempt_id=?3 AND owner_id=?4 AND event_sequence=?6",
            params![owner.key.case_id,owner.key.run_id,owner.attempt_id,owner.owner_id,sequence,previous])?,1);
        conn.execute("INSERT INTO structure_run_events(case_id,run_id,sequence,attempt_id,work_key,event_json)
            VALUES(?1,?2,?3,?4,?5,?6)",params![owner.key.case_id,owner.key.run_id,sequence,owner.attempt_id,
            record.work_key,serde_json::to_string(&event).map_err(|error|DbError::System(error.to_string()))?])?;
        conn.execute("INSERT INTO structure_run_activity_links(case_id,run_id,attempt_id,work_key,activity_run_id,event_sequence)
            VALUES(?1,?2,?3,?4,?5,?6)",params![owner.key.case_id,owner.key.run_id,owner.attempt_id,
            record.work_key,record.run_id,sequence])?;
        Ok(())
    })?;
    let violations: u64 = read_conn(session).query_row(
        "SELECT COUNT(*) FROM pragma_foreign_key_check",
        [],
        |row| row.get(0),
    )?;
    assert_eq!(violations, 0);
    Ok(())
}
