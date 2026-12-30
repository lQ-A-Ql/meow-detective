//! Focused receipt and bootstrap-input storage fixtures.

use domain::structure::{SourceRevisionContent, SourceRevisionRef, StructureIntakeRef};
use rusqlite::params;

use crate::{
    repositories::structure_receipt_repo::{StoredStructureReceipt, StructureReceiptScope},
    session::{read_conn, write_conn},
    CaseReadAccess, CaseWriteAccess, DbResult,
};

/// Probe receipt-body and run-binding constraints within the caller's transaction.
pub fn insert_body_and_run_binding_without_validation(
    session: &(impl CaseWriteAccess + ?Sized),
    scope: &StructureReceiptScope,
    receipt: &StoredStructureReceipt,
) -> DbResult<usize> {
    write_conn(session).execute(
        "INSERT INTO structure_receipt_bodies(case_id,attempt_id,owner_id,source_id,
            source_revision,receipt_id,receipt_kind,receipt_json)
         VALUES(?1,?2,?3,?4,?5,?6,?7,?8)",
        params![
            scope.owner.key.case_id,
            scope.owner.attempt_id,
            scope.owner.owner_id,
            scope.source_revision.source_id,
            scope.source_revision.revision,
            receipt.id(),
            receipt.kind(),
            serde_json::to_string(receipt).expect("serialize receipt fixture"),
        ],
    )?;
    insert_run_binding_without_validation(session, scope, receipt.id())
}

/// Probe schema ownership and revision checks independently of repository validation.
pub fn insert_run_binding_without_validation(
    session: &(impl CaseWriteAccess + ?Sized),
    scope: &StructureReceiptScope,
    receipt_id: &str,
) -> DbResult<usize> {
    Ok(write_conn(session).execute(
        "INSERT INTO structure_receipt_runs(case_id,run_id,attempt_id,owner_id,
            source_id,source_revision,receipt_id) VALUES(?1,?2,?3,?4,?5,?6,?7)",
        params![
            scope.owner.key.case_id,
            scope.owner.key.run_id,
            scope.owner.attempt_id,
            scope.owner.owner_id,
            scope.source_revision.source_id,
            scope.source_revision.revision,
            receipt_id,
        ],
    )?)
}

/// Count immutable native bodies and independent run associations.
pub fn stored_receipt_counts(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<(u64, u64)> {
    Ok(read_conn(session).query_row(
        "SELECT (SELECT COUNT(*) FROM structure_receipt_bodies),
            (SELECT COUNT(*) FROM structure_receipt_runs)",
        [],
        |row| Ok((row.get(0)?, row.get(1)?)),
    )?)
}

/// Exercise every immutable receipt surface with recursive triggers disabled.
pub fn assert_receipt_mutations_rejected_with_recursive_triggers_disabled(
    session: &(impl CaseWriteAccess + ?Sized),
) -> DbResult<()> {
    let conn = write_conn(session);
    conn.pragma_update(None, "recursive_triggers", false)?;
    for sql in [
        "UPDATE structure_receipts SET receipt_json=receipt_json",
        "DELETE FROM structure_receipts",
        "INSERT OR REPLACE INTO structure_receipts SELECT * FROM structure_receipts",
        "UPDATE structure_receipt_bodies SET receipt_json=receipt_json",
        "DELETE FROM structure_receipt_bodies",
        "INSERT OR REPLACE INTO structure_receipt_bodies SELECT * FROM structure_receipt_bodies",
        "UPDATE structure_receipt_runs SET run_id=run_id",
        "DELETE FROM structure_receipt_runs",
        "INSERT OR REPLACE INTO structure_receipt_runs SELECT * FROM structure_receipt_runs",
        "INSERT OR REPLACE INTO structure_receipt_runs SELECT sequence,case_id,'run-b',
            attempt_id,owner_id,source_id,source_revision,receipt_id FROM structure_receipt_runs",
    ] {
        assert!(conn.execute(sql, []).is_err(), "{sql}");
    }
    Ok(())
}

/// Seed a precise historical revision to exercise values above JavaScript precision.
pub fn insert_exact_source_revision(
    session: &(impl CaseWriteAccess + ?Sized),
    source: &SourceRevisionRef,
    content: &SourceRevisionContent,
) -> DbResult<()> {
    write_conn(session).execute(
        "INSERT INTO source_revisions(case_id,source_id,revision,content_json) VALUES(?1,?2,?3,?4)",
        params![
            source.case_id,
            source.source_id,
            source.revision,
            serde_json::to_string(content).expect("serialize source revision fixture"),
        ],
    )?;
    Ok(())
}

/// Read the persisted receipt JSON to check exact numeric storage.
pub fn sole_receipt_json(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<String> {
    Ok(
        read_conn(session).query_row("SELECT receipt_json FROM structure_receipts", [], |row| {
            row.get(0)
        })?,
    )
}

/// Remove a current intake after recording its immutable run-input history.
pub fn delete_intake_after_recording(
    session: &(impl CaseWriteAccess + ?Sized),
    input: &StructureIntakeRef,
) -> DbResult<()> {
    write_conn(session).execute(
        "DELETE FROM structure_intakes WHERE case_id=?1 AND ticket_id=?2",
        params![input.case_id, input.ticket_id],
    )?;
    Ok(())
}

/// Check update, delete, and replacement protection on immutable run inputs.
pub fn assert_stored_run_input_mutations_rejected(
    session: &(impl CaseWriteAccess + ?Sized),
) -> DbResult<()> {
    for sql in [
        "UPDATE structure_run_inputs SET result_kind='frozen'",
        "DELETE FROM structure_run_inputs",
        "INSERT OR REPLACE INTO structure_run_inputs SELECT * FROM structure_run_inputs",
    ] {
        assert!(
            matches!(
                write_conn(session).execute(sql, []),
                Err(rusqlite::Error::SqliteFailure(_, _))
            ),
            "{sql}"
        );
    }
    Ok(())
}

/// Probe the immutable row deletion guard before deleting the owning case.
pub fn delete_run_inputs_without_case_deletion(
    session: &(impl CaseWriteAccess + ?Sized),
    case_id: &str,
) -> DbResult<usize> {
    Ok(write_conn(session).execute(
        "DELETE FROM structure_run_inputs WHERE case_id=?1",
        [case_id],
    )?)
}

/// Verify case deletion removes all bootstrap control/history rows consistently.
pub fn assert_bootstrap_history_empty_and_consistent(
    session: &(impl CaseReadAccess + ?Sized),
) -> DbResult<()> {
    let conn = read_conn(session);
    for table in [
        "structure_run_inputs",
        "structure_intakes",
        "structure_runs",
        "structure_run_attempts",
    ] {
        let count: u64 = conn.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |row| {
            row.get(0)
        })?;
        assert_eq!(count, 0, "{table}");
    }
    let violations: u64 =
        conn.query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
            row.get(0)
        })?;
    assert_eq!(violations, 0);
    Ok(())
}

/// Establish the deferred transaction's read snapshot without upgrading it to a writer.
pub fn read_registered_run_count(session: &(impl CaseReadAccess + ?Sized)) -> DbResult<u64> {
    Ok(
        read_conn(session)
            .query_row("SELECT COUNT(*) FROM structure_runs", [], |row| row.get(0))?,
    )
}
