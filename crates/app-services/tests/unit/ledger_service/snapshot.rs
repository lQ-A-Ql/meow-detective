use super::*;
use persistence_sqlite::repositories::audit_repo::{AuditAction, AuditRepo};
use std::sync::{
    atomic::{AtomicUsize, Ordering},
    Arc,
};

#[test]
fn subsequent_page_performs_bounded_sqlite_work_and_keeps_the_observation_connection() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/ledger-page-work");
    std::fs::create_dir_all(&root).unwrap();
    let directory = tempfile::tempdir_in(root).unwrap();
    let database = directory.path().join("app.db");
    let writer = persistence_sqlite::open_or_create(&database).unwrap();
    persistence_sqlite::runner::run_all(&writer).unwrap();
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
    let instructions = Arc::new(AtomicUsize::new(0));
    let count = instructions.clone();
    let observation_handle = {
        let mut guard = service.snapshot.lock().unwrap();
        let snapshot = guard.as_mut().unwrap();
        snapshot
            .connection
            .progress_handler(
                1,
                Some(move || {
                    count.fetch_add(1, Ordering::Relaxed);
                    false
                }),
            )
            .unwrap();
        &snapshot.connection as *const Connection as usize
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
    let current_handle = &snapshot.connection as *const Connection as usize;
    assert_eq!(observation_handle, current_handle);
    assert!(snapshot.connection.is_readonly("main").unwrap());
}

#[test]
fn changing_an_unrelated_table_invalidates_the_verified_observation() {
    let root =
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/ledger-version-observation");
    std::fs::create_dir_all(&root).unwrap();
    let directory = tempfile::tempdir_in(root).unwrap();
    let database = directory.path().join("app.db");
    let writer = persistence_sqlite::open_or_create(&database).unwrap();
    persistence_sqlite::runner::run_all(&writer).unwrap();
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
    writer
        .execute(
            "CREATE TABLE ledger_observation_test(id INTEGER PRIMARY KEY)",
            [],
        )
        .unwrap();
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
