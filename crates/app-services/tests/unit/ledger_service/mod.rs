use crate::ledger_service::{
    get_proof, seal_next_batch, LedgerPageRequest, LedgerService, LedgerServiceError,
};
use domain::verify_merkle_proof;
use persistence_sqlite::repositories::audit_repo::{AuditAction, AuditRepo};

struct Case {
    directory: tempfile::TempDir,
    connection: persistence_sqlite::CaseWriteSession,
}

impl Case {
    fn new() -> Self {
        let root =
            std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../.codex-tmp/ledger-tests");
        std::fs::create_dir_all(&root).unwrap();
        let directory = tempfile::tempdir_in(root).unwrap();
        let connection =
            persistence_sqlite::CaseWriteSession::open_or_create(&directory.path().join("app.db"))
                .unwrap();
        connection.run_migrations().unwrap();

        Self {
            directory,
            connection,
        }
    }

    fn page(
        &self,
        service: &LedgerService,
        limit: u32,
        cursor: Option<String>,
    ) -> Result<crate::ledger_service::LedgerSnapshot, LedgerServiceError> {
        service.snapshot(
            &self.directory.path().join("app.db"),
            "case-1",
            "session-1",
            LedgerPageRequest {
                limit: Some(limit),
                cursor,
            },
        )
    }

    fn append(&self, case_id: &str) {
        AuditRepo::new(&self.connection)
            .log_simple(Some(case_id), &AuditAction::CaseOpen, Some(case_id))
            .unwrap();
    }
}

#[test]
fn snapshot_seal_and_proof_round_trip() {
    let mut case = Case::new();
    let service = LedgerService::default();
    case.append("case-1");
    case.append("case-1");
    let before = case.page(&service, 10, None).unwrap();
    assert_eq!(before.entries.len(), 2);
    assert!(before.verification.valid);
    assert!(before.batch_verification.valid);
    assert!(before.batches.is_empty());
    assert_eq!(before.head_sequence, 2);
    assert_eq!(before.head_hash, before.verification.head_hash);

    let batch = seal_next_batch(&mut case.connection, "case-1")
        .unwrap()
        .unwrap();
    assert_eq!(batch.entry_count, 2);
    let proof = get_proof(&case.connection, "case-1", &batch.id, 2).unwrap();
    assert!(verify_merkle_proof(&proof.proof, &proof.batch.merkle_root));
    assert_eq!(proof.entry_hash, proof.proof.leaf_hash);
    let after = case.page(&service, 10, None).unwrap();
    assert!(after.verification.valid);
    assert!(after.batch_verification.valid);
    assert_eq!(after.batches.len(), 1);
}

#[test]
fn sealing_is_incremental_and_case_scoped() {
    let mut case = Case::new();
    case.append("case-1");
    case.append("case-2");
    let first = seal_next_batch(&mut case.connection, "case-1")
        .unwrap()
        .unwrap();
    assert!(seal_next_batch(&mut case.connection, "case-1")
        .unwrap()
        .is_none());
    let second = seal_next_batch(&mut case.connection, "case-2")
        .unwrap()
        .unwrap();
    assert_ne!(first.merkle_root, second.merkle_root);
}

#[test]
fn snapshot_rejects_unbounded_page_requests() {
    let case = Case::new();
    for limit in [0, 501] {
        let error = case
            .page(&LedgerService::default(), limit, None)
            .err()
            .unwrap();
        assert!(error.to_string().contains("page size"));
    }
}

#[test]
fn snapshot_pagination_bounds_entries_and_batches_and_reuses_verification() {
    let mut case = Case::new();
    let service = LedgerService::default();
    for _ in 0..3 {
        case.append("case-1");
        case.append("case-1");
        seal_next_batch(&mut case.connection, "case-1")
            .unwrap()
            .unwrap();
    }
    let mut page = case.page(&service, 1, None).unwrap();
    let snapshot_id = page.snapshot_id.clone();
    let mut entries = Vec::new();
    let mut batches = Vec::new();
    loop {
        assert_eq!(page.snapshot_id, snapshot_id);
        assert_eq!(page.verification.entry_count, 6);
        assert_eq!(page.batch_verification.batch_count, 3);
        assert!(page.entries.len() <= 1);
        assert!(page.batches.len() <= 1);
        entries.extend(page.entries.into_iter().map(|entry| entry.sequence));
        batches.extend(page.batches.into_iter().map(|batch| batch.start_sequence));
        let Some(cursor) = page.next_cursor else {
            break;
        };
        page = case.page(&service, 1, Some(cursor)).unwrap();
    }
    assert_eq!(entries, [1, 2, 3, 4, 5, 6]);
    assert_eq!(batches, [1, 3, 5]);
}

#[test]
fn unchanged_head_cannot_hide_modified_earlier_record() {
    let case = Case::new();
    let service = LedgerService::default();
    case.append("case-1");
    case.append("case-1");
    let first = case.page(&service, 1, None).unwrap();
    persistence_sqlite::test_fixtures::app_services::unit::lifecycle::tamper_first_ledger_details(
        &case.connection,
    )
    .unwrap();
    assert!(matches!(
        case.page(&service, 1, first.next_cursor),
        Err(LedgerServiceError::SnapshotChanged)
    ));
    let refreshed = case.page(&service, 1, None).unwrap();
    assert!(!refreshed.verification.valid);
    assert_eq!(refreshed.head_hash, first.head_hash);
}

#[test]
fn appended_entries_and_new_batches_require_explicit_refresh() {
    let mut case = Case::new();
    let service = LedgerService::default();
    case.append("case-1");
    case.append("case-1");
    let original = case.page(&service, 1, None).unwrap();
    case.append("case-1");
    assert!(matches!(
        case.page(&service, 1, original.next_cursor),
        Err(LedgerServiceError::SnapshotChanged)
    ));
    let refreshed = case.page(&service, 1, None).unwrap();
    seal_next_batch(&mut case.connection, "case-1")
        .unwrap()
        .unwrap();
    assert!(matches!(
        case.page(&service, 1, refreshed.next_cursor),
        Err(LedgerServiceError::SnapshotChanged)
    ));
}

#[test]
fn closing_or_replacing_the_case_session_releases_snapshot_and_cursor() {
    let case = Case::new();
    let service = LedgerService::default();
    case.append("case-1");
    case.append("case-1");
    let first = case.page(&service, 1, None).unwrap();
    service.clear().unwrap();
    assert!(matches!(
        case.page(&service, 1, first.next_cursor),
        Err(LedgerServiceError::SnapshotChanged)
    ));
    let second = case.page(&service, 1, None).unwrap();
    let error = service
        .snapshot(
            &case.directory.path().join("app.db"),
            "case-1",
            "new-session",
            LedgerPageRequest {
                limit: Some(1),
                cursor: second.next_cursor,
            },
        )
        .err()
        .unwrap();
    assert!(matches!(error, LedgerServiceError::SnapshotChanged));
    let third = service
        .snapshot(
            &case.directory.path().join("app.db"),
            "case-1",
            "new-session",
            LedgerPageRequest {
                limit: Some(1),
                cursor: None,
            },
        )
        .unwrap();
    assert_ne!(second.snapshot_id, third.snapshot_id);
}

#[test]
fn cursor_limit_case_and_snapshot_identity_cannot_be_replaced() {
    let case = Case::new();
    let service = LedgerService::default();
    case.append("case-1");
    case.append("case-1");
    let first = case.page(&service, 1, None).unwrap();
    assert!(matches!(
        case.page(&service, 2, first.next_cursor.clone()),
        Err(LedgerServiceError::SnapshotChanged)
    ));
    let replaced = case.page(&service, 1, None).unwrap();
    assert_ne!(first.snapshot_id, replaced.snapshot_id);
    assert!(matches!(
        case.page(&service, 1, first.next_cursor),
        Err(LedgerServiceError::SnapshotChanged)
    ));
    let foreign = service.snapshot(
        &case.directory.path().join("app.db"),
        "case-2",
        "session-1",
        LedgerPageRequest {
            limit: Some(1),
            cursor: replaced.next_cursor,
        },
    );
    assert!(matches!(foreign, Err(LedgerServiceError::SnapshotChanged)));
}

#[test]
fn proof_lookup_is_case_scoped() {
    let mut case = Case::new();
    case.append("case-1");
    let batch = seal_next_batch(&mut case.connection, "case-1")
        .unwrap()
        .unwrap();
    let error = get_proof(&case.connection, "case-2", &batch.id, 1).unwrap_err();
    assert!(error.to_string().contains("not found"));
}
