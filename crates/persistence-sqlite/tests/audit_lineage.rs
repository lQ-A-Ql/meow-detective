use persistence_sqlite::{
    open_in_memory,
    repositories::{
        audit_repo::{AuditAction, AuditRepo},
        ledger_repo::LedgerRepo,
    },
    runner,
};
use rusqlite::{Connection, Transaction, TransactionBehavior};

fn connection() -> Connection {
    let connection = open_in_memory().unwrap();
    runner::run_all(&connection).unwrap();
    connection
        .execute(
            "INSERT INTO cases(id,name) VALUES('case-a','Lineage audit')",
            [],
        )
        .unwrap();
    connection
}

#[test]
fn lineage_actions_return_the_existing_forensic_ledger_entry_and_resource() {
    let connection = connection();
    let repository = AuditRepo::new(&connection);
    let tx = Transaction::new_unchecked(&connection, TransactionBehavior::Immediate).unwrap();
    for (index, action) in [
        AuditAction::LineageAssertionPublish,
        AuditAction::LineageAssertionHead,
        AuditAction::LineageExecutionRecord,
    ]
    .into_iter()
    .enumerate()
    {
        let entry = repository
            .log_with_ledger_in_transaction(
                &tx,
                Some("case-a"),
                "system",
                &action,
                Some("semantic-version-a"),
                "{}",
            )
            .unwrap();
        assert_eq!(entry.sequence, index as u64 + 1);
        assert_eq!(entry.action, action.as_str());
        assert_eq!(entry.resource_type, "evidence_lineage");
        assert_eq!(entry.case_id.as_deref(), Some("case-a"));
    }
    tx.commit().unwrap();
    assert_eq!(repository.count(Some("case-a")).unwrap(), 3);
    assert!(
        LedgerRepo::new(&connection)
            .verify(Some("case-a"))
            .unwrap()
            .valid
    );
}

#[test]
fn caller_rollback_removes_audit_ledger_and_case_projection_together() {
    let connection = connection();
    let repository = AuditRepo::new(&connection);
    let tx = Transaction::new_unchecked(&connection, TransactionBehavior::Immediate).unwrap();
    tx.execute("UPDATE cases SET notes='published' WHERE id='case-a'", [])
        .unwrap();
    repository
        .log_with_ledger_in_transaction(
            &tx,
            Some("case-a"),
            "system",
            &AuditAction::LineageAssertionPublish,
            Some("semantic-version-a"),
            "{}",
        )
        .unwrap();
    tx.rollback().unwrap();
    assert_eq!(repository.count(Some("case-a")).unwrap(), 0);
    assert_eq!(
        LedgerRepo::new(&connection)
            .verify(Some("case-a"))
            .unwrap()
            .entry_count,
        0
    );
    let notes: Option<String> = connection
        .query_row("SELECT notes FROM cases WHERE id='case-a'", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(notes.is_none());
}

#[test]
fn ledger_required_audit_reports_missing_schema_to_the_publication_caller() {
    let connection = connection();
    connection
        .execute_batch("DROP TABLE forensic_ledger")
        .unwrap();
    let tx = Transaction::new_unchecked(&connection, TransactionBehavior::Immediate).unwrap();
    assert!(AuditRepo::new(&connection)
        .log_with_ledger_in_transaction(
            &tx,
            Some("case-a"),
            "system",
            &AuditAction::LineageAssertionPublish,
            Some("semantic-version-a"),
            "{}",
        )
        .is_err());
    tx.rollback().unwrap();
    assert_eq!(
        AuditRepo::new(&connection).count(Some("case-a")).unwrap(),
        0
    );
}

#[test]
fn normal_audit_entry_point_records_lineage_actions_in_the_existing_ledger() {
    let connection = connection();
    AuditRepo::new(&connection)
        .log(
            Some("case-a"),
            "system",
            &AuditAction::LineageExecutionRecord,
            Some("execution-a"),
            "{}",
        )
        .unwrap();
    let entries = AuditRepo::new(&connection)
        .query(Some("case-a"), Some("lineage.execution.record"), 1, 0)
        .unwrap();
    assert_eq!(entries.len(), 1);
    assert_eq!(entries[0].resource_type, "evidence_lineage");
    let verification = LedgerRepo::new(&connection).verify(Some("case-a")).unwrap();
    assert!(verification.valid);
    assert_eq!(verification.entry_count, 1);
}
