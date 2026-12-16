use domain::CaseId;
use persistence_sqlite::{
    repositories::{
        audit_repo::{AuditAction, AuditRepo},
        case_repo::CaseRepo,
        ledger_repo::LedgerRepo,
    },
    test_fixtures::{audit::remove_required_ledger, insert_case},
    CaseWriteSession, DbError, DbResult,
};

fn connection() -> CaseWriteSession {
    let connection = CaseWriteSession::open_in_memory().unwrap();
    connection.run_migrations().unwrap();
    insert_case(&connection, "case-a", "Lineage audit").unwrap();
    connection
}

#[test]
fn lineage_actions_return_the_existing_forensic_ledger_entry_and_resource() {
    let mut connection = connection();
    connection
        .with_immediate_tx(|tx| -> DbResult<()> {
            let repository = AuditRepo::new(tx);
            for (index, action) in [
                AuditAction::LineageAssertionPublish,
                AuditAction::LineageAssertionHead,
                AuditAction::LineageExecutionRecord,
            ]
            .into_iter()
            .enumerate()
            {
                let entry = repository.log_with_ledger_in_transaction(
                    tx,
                    Some("case-a"),
                    "system",
                    &action,
                    Some("semantic-version-a"),
                    "{}",
                )?;
                assert_eq!(entry.sequence, index as u64 + 1);
                assert_eq!(entry.action, action.as_str());
                assert_eq!(entry.resource_type, "evidence_lineage");
                assert_eq!(entry.case_id.as_deref(), Some("case-a"));
            }
            Ok(())
        })
        .unwrap();
    assert_eq!(
        AuditRepo::new(&connection).count(Some("case-a")).unwrap(),
        3
    );
    assert!(
        LedgerRepo::new(&connection)
            .verify(Some("case-a"))
            .unwrap()
            .valid
    );
}

#[test]
fn caller_rollback_removes_audit_ledger_and_case_projection_together() {
    let mut connection = connection();
    let result = connection.with_immediate_tx(|tx| -> DbResult<()> {
        let repository = CaseRepo::new(tx);
        let mut case = repository.find_by_id(&CaseId("case-a".into()))?.unwrap();
        case.notes = Some("published".into());
        repository.update(&case)?;
        AuditRepo::new(tx).log_with_ledger_in_transaction(
            tx,
            Some("case-a"),
            "system",
            &AuditAction::LineageAssertionPublish,
            Some("semantic-version-a"),
            "{}",
        )?;
        Err(DbError::System("rollback fixture publication".into()))
    });
    assert!(result.is_err());
    assert_eq!(
        AuditRepo::new(&connection).count(Some("case-a")).unwrap(),
        0
    );
    assert_eq!(
        LedgerRepo::new(&connection)
            .verify(Some("case-a"))
            .unwrap()
            .entry_count,
        0
    );
    let case = CaseRepo::new(&connection)
        .find_by_id(&CaseId("case-a".into()))
        .unwrap()
        .unwrap();
    assert!(case.notes.is_none());
}

#[test]
fn ledger_required_audit_reports_missing_schema_to_the_publication_caller() {
    let mut connection = connection();
    remove_required_ledger(&connection).unwrap();
    let result = connection.with_immediate_tx(|tx| {
        AuditRepo::new(tx).log_with_ledger_in_transaction(
            tx,
            Some("case-a"),
            "system",
            &AuditAction::LineageAssertionPublish,
            Some("semantic-version-a"),
            "{}",
        )
    });
    assert!(result.is_err());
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
