use super::*;
use persistence_sqlite::repositories::audit_repo::{AuditAction, AuditRepo};
use std::sync::atomic::Ordering;

#[test]
fn subsequent_page_performs_bounded_sqlite_work_and_keeps_the_observation_connection() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/ledger-page-work");
    std::fs::create_dir_all(&root).unwrap();
    let directory = tempfile::tempdir_in(root).unwrap();
    let database = directory.path().join("app.db");
    let writer = persistence_sqlite::CaseWriteSession::open_or_create(&database).unwrap();
    writer.run_migrations().unwrap();

    let audit = AuditRepo::new(&writer);
    for _ in 0..600 {
        audit
            .log_simple(Some("case"), &AuditAction::CaseOpen, Some("case"))
            .unwrap();
    }
    let service = LedgerService::default();
    let first = service
        .snapshot(
            &database,
            "case",
            "session",
            LedgerPageRequest {
                limit: Some(1),
                cursor: None,
            },
        )
        .unwrap();
    let (instructions, observation_handle) = {
        let mut guard = service.snapshot.lock().unwrap();
        let snapshot = guard.as_mut().unwrap();
        let instructions = persistence_sqlite::test_fixtures::app_services::unit::lifecycle::observe_ledger_page_work(&mut snapshot.connection).unwrap();
        (
            instructions,
            &snapshot.connection as *const persistence_sqlite::CaseReadSession as usize,
        )
    };
    let next = service
        .snapshot(
            &database,
            "case",
            "session",
            LedgerPageRequest {
                limit: Some(1),
                cursor: first.next_cursor,
            },
        )
        .unwrap();
    assert_eq!(next.entries[0].sequence, 2);
    assert_eq!(next.verification.entry_count, 600);
    assert!(
        instructions.load(Ordering::Relaxed) < 1000,
        "a single page must not rescan the ledger"
    );
    let guard = service.snapshot.lock().unwrap();
    let snapshot = guard.as_ref().unwrap();
    let current_handle =
        &snapshot.connection as *const persistence_sqlite::CaseReadSession as usize;
    assert_eq!(observation_handle, current_handle);
    assert!(
        persistence_sqlite::test_fixtures::app_services::unit::lifecycle::case_reader_is_read_only(
            &snapshot.connection
        )
        .unwrap()
    );
}

#[test]
fn changing_an_unrelated_table_invalidates_the_verified_observation() {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/ledger-version-observation");
    std::fs::create_dir_all(&root).unwrap();
    let directory = tempfile::tempdir_in(root).unwrap();
    let database = directory.path().join("app.db");
    let writer = persistence_sqlite::CaseWriteSession::open_or_create(&database).unwrap();
    writer.run_migrations().unwrap();

    for _ in 0..2 {
        AuditRepo::new(&writer)
            .log_simple(Some("case"), &AuditAction::CaseOpen, None)
            .unwrap();
    }
    let service = LedgerService::default();
    let first = service
        .snapshot(
            &database,
            "case",
            "session",
            LedgerPageRequest {
                limit: Some(1),
                cursor: None,
            },
        )
        .unwrap();
    persistence_sqlite::test_fixtures::app_services::unit::lifecycle::change_unrelated_ledger_schema(&writer).unwrap();
    let result = service.snapshot(
        &database,
        "case",
        "session",
        LedgerPageRequest {
            limit: Some(1),
            cursor: first.next_cursor,
        },
    );
    assert!(matches!(result, Err(LedgerServiceError::SnapshotChanged)));
    assert!(service.snapshot.lock().unwrap().is_none());
}
