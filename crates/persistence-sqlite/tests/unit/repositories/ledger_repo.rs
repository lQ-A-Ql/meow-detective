use super::*;
use crate::repositories::audit_repo::{AuditAction, AuditRepo};

fn setup_conn() -> crate::CaseWriteSession {
    let session = crate::CaseWriteSession::open_in_memory().unwrap();
    session.run_migrations().unwrap();
    session
}

#[test]
fn audit_events_append_to_a_case_chain_and_verify() {
    let conn = setup_conn();
    let audit = AuditRepo::new(&conn);

    audit
        .log_simple(Some("case-1"), &AuditAction::CaseCreate, Some("case-1"))
        .unwrap();
    audit
        .log_simple(Some("case-1"), &AuditAction::CaseOpen, Some("case-1"))
        .unwrap();

    let verification = LedgerRepo::new(&conn).verify(Some("case-1")).unwrap();
    assert!(verification.valid, "verification failed: {verification:?}");
    assert_eq!(verification.entry_count, 2);
    assert!(verification.head_hash.is_some());
    assert_eq!(AuditRepo::new(&conn).count(Some("case-1")).unwrap(), 2);
}

#[test]
fn ledger_verification_detects_payload_tampering() {
    let conn = setup_conn();
    AuditRepo::new(&conn)
        .log_simple(Some("case-1"), &AuditAction::CaseCreate, Some("case-1"))
        .unwrap();

    crate::session::write_conn(&conn)
        .execute(
            "UPDATE forensic_ledger SET details = ?1 WHERE scope_key = ?2 AND sequence = 1",
            rusqlite::params![r#"{"tampered":true}"#, "case-1"],
        )
        .unwrap();

    let verification = LedgerRepo::new(&conn).verify(Some("case-1")).unwrap();
    assert!(!verification.valid);
    assert_eq!(verification.entry_count, 0);
    assert!(verification
        .first_error
        .as_deref()
        .is_some_and(|error| error.contains("entry hash mismatch")));
}

#[test]
fn ledger_chains_are_isolated_by_case_and_global_scope() {
    let conn = setup_conn();
    let audit = AuditRepo::new(&conn);
    audit
        .log_simple(Some("case-1"), &AuditAction::CaseCreate, Some("case-1"))
        .unwrap();
    audit
        .log_simple(Some("case-2"), &AuditAction::CaseCreate, Some("case-2"))
        .unwrap();
    audit
        .log_simple(
            None,
            &AuditAction::McpToolCall,
            Some("forensics.get_current_case"),
        )
        .unwrap();

    assert_eq!(
        LedgerRepo::new(&conn)
            .verify(Some("case-1"))
            .unwrap()
            .entry_count,
        1
    );
    assert_eq!(
        LedgerRepo::new(&conn)
            .verify(Some("case-2"))
            .unwrap()
            .entry_count,
        1
    );
    assert_eq!(LedgerRepo::new(&conn).verify(None).unwrap().entry_count, 1);
}

#[test]
fn audit_and_ledger_write_roll_back_together() {
    let conn = setup_conn();
    crate::session::write_conn(&conn)
        .execute_batch(
            "CREATE TRIGGER reject_ledger_write
         BEFORE INSERT ON forensic_ledger
         BEGIN SELECT RAISE(ABORT, 'ledger unavailable'); END;",
        )
        .unwrap();

    let result =
        AuditRepo::new(&conn).log_simple(Some("case-1"), &AuditAction::CaseCreate, Some("case-1"));
    assert!(result.is_err());
    assert_eq!(AuditRepo::new(&conn).count(Some("case-1")).unwrap(), 0);
    let ledger_count: i64 = crate::session::read_conn(&conn)
        .query_row(
            "SELECT COUNT(*) FROM forensic_ledger WHERE scope_key = 'case-1'",
            [],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(ledger_count, 0);
}

#[test]
fn batch_sealing_is_bounded_and_incremental() {
    let conn = setup_conn();
    let repo = LedgerRepo::new(&conn);
    for sequence in 0..1_001 {
        repo.append_audit_event(LedgerEventInput {
            case_id: Some("case-1"),
            audit_id: &format!("audit-{sequence}"),
            actor_id: "tester",
            action: "append",
            resource_type: "test",
            resource_id: None,
            details: "{}",
        })
        .unwrap();
    }

    let first = repo.seal_next_batch(Some("case-1")).unwrap().unwrap();
    assert_eq!(first.entry_count, 1_000);
    let second = repo.seal_next_batch(Some("case-1")).unwrap().unwrap();
    assert_eq!(second.start_sequence, 1_001);
    assert_eq!(second.entry_count, 1);
    assert!(repo.seal_next_batch(Some("case-1")).unwrap().is_none());
    assert!(repo.verify_batches(Some("case-1")).unwrap().valid);
}

#[test]
fn tampered_chain_cannot_be_sealed() {
    let conn = setup_conn();
    let repo = LedgerRepo::new(&conn);
    repo.append_audit_event(LedgerEventInput {
        case_id: Some("case-1"),
        audit_id: "audit-1",
        actor_id: "tester",
        action: "append",
        resource_type: "test",
        resource_id: None,
        details: "{}",
    })
    .unwrap();
    crate::session::write_conn(&conn)
        .execute(
            "UPDATE forensic_ledger SET details = 'tampered' WHERE scope_key = 'case-1'",
            [],
        )
        .unwrap();

    let error = repo.seal_next_batch(Some("case-1")).unwrap_err();
    assert!(error.to_string().contains("invalid ledger"));
    assert!(repo.list_batches(Some("case-1")).unwrap().is_empty());
}

#[test]
fn batch_verification_detects_root_tampering() {
    let conn = setup_conn();
    let repo = LedgerRepo::new(&conn);
    repo.append_audit_event(LedgerEventInput {
        case_id: Some("case-1"),
        audit_id: "audit-1",
        actor_id: "tester",
        action: "append",
        resource_type: "test",
        resource_id: None,
        details: "{}",
    })
    .unwrap();
    let batch = repo.seal_next_batch(Some("case-1")).unwrap().unwrap();
    crate::session::write_conn(&conn)
        .execute(
            "UPDATE forensic_ledger_batches SET merkle_root = ?1 WHERE id = ?2",
            rusqlite::params!["0".repeat(64), batch.id],
        )
        .unwrap();

    let verification = repo.verify_batches(Some("case-1")).unwrap();
    assert!(!verification.valid);
    assert!(verification
        .first_error
        .as_deref()
        .is_some_and(|error| error.contains("merkle root mismatch")));
}
