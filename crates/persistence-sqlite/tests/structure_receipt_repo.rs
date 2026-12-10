use std::{
    collections::BTreeSet,
    path::PathBuf,
    sync::{Arc, Barrier},
};

use domain::structure::{
    canonical_identity_digest, AcquisitionId, ByteRangeSet, ReadVerification, RunKey, RunOwner,
    RunRequestEnvelope, RunState, SnapshotAnalysisReceipt, SourceRevisionContent,
    StructureAttemptRef, VerificationReceipt, VerificationReceiptIdentity,
};
use domain::{CaseId, DataSourceId};
use persistence_sqlite::{
    open_existing, open_in_memory, open_or_create,
    repositories::{
        audit_repo::AuditRepo,
        case_repo::CaseRepo,
        datasource_repo::DataSourceRepo,
        ledger_repo::LedgerRepo,
        source_revision_repo::SourceRevisionRepo,
        structure_receipt_repo::{
            StoredStructureReceipt, StructureReceiptCursor, StructureReceiptError,
            StructureReceiptPageRequest, StructureReceiptRepo, StructureReceiptRunCursor,
            StructureReceiptRunPageRequest, StructureReceiptScope,
            MAX_STRUCTURE_RECEIPT_PAGE_BYTES, MAX_STRUCTURE_RECEIPT_PAGE_ROWS,
        },
        structure_run_repo::{RunRegistration, StructureRunRepo},
    },
    runner,
};
use rusqlite::{params, Connection, Transaction, TransactionBehavior};
use serde_json::json;
use sha2::{Digest, Sha256};

const INPUT: &[u8] = b"immutable structure receipt storage";

fn assert_stored(
    conn: &Connection,
    scope: &StructureReceiptScope,
    receipt: &StoredStructureReceipt,
) {
    let stored = StructureReceiptRepo::new(conn)
        .get(scope, receipt.id())
        .unwrap();
    assert_eq!(stored.as_ref(), Some(receipt));
    let stored = StructureReceiptRepo::new(conn)
        .get_for_run(&scope.owner, receipt.id())
        .unwrap();
    assert_eq!(stored.as_ref(), Some(receipt));
}

fn raw_insert(
    conn: &Connection,
    scope: &StructureReceiptScope,
    receipt: &StoredStructureReceipt,
) -> rusqlite::Result<usize> {
    let tx = Transaction::new_unchecked(conn, TransactionBehavior::Immediate)?;
    tx.execute(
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
            serde_json::to_string(receipt).unwrap(),
        ],
    )?;
    let inserted = raw_run_binding(&tx, scope, receipt.id())?;
    tx.commit()?;
    Ok(inserted)
}

fn raw_run_binding(
    conn: &Connection,
    scope: &StructureReceiptScope,
    receipt_id: &str,
) -> rusqlite::Result<usize> {
    conn.execute(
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
    )
}

fn register_run(conn: &Connection, owner: &RunOwner) {
    let registration = RunRegistration {
        owner: owner.clone(),
        client_request_key: format!("client:{}", owner.key.run_id),
        request: RunRequestEnvelope::from_json(
            "structure-submission-v1",
            hex::encode(Sha256::digest(INPUT)),
            r#"{"caseId":"case-a","goals":["inventory"],"targets":[]}"#,
        )
        .unwrap(),
        engine_version: "structure-runtime-v1".into(),
        policy_version: "structure-runtime-v1".into(),
        job_id: None,
    };
    StructureRunRepo::new(conn).create(&registration).unwrap();
}

fn start_another_run(
    conn: &Connection,
    original: &StructureReceiptScope,
    run_id: &str,
) -> StructureReceiptScope {
    let mut scope = original.clone();
    scope.owner.key.run_id = run_id.into();
    register_run(conn, &scope.owner);
    StructureRunRepo::new(conn)
        .transition(&scope.owner, RunState::Queued, RunState::Running)
        .unwrap();
    scope
}

fn assert_counts(conn: &Connection, bodies: u64, usages: u64) {
    let actual: (u64, u64) = conn
        .query_row(
            "SELECT (SELECT COUNT(*) FROM structure_receipt_bodies),
                (SELECT COUNT(*) FROM structure_receipt_runs)",
            [],
            |row| Ok((row.get(0)?, row.get(1)?)),
        )
        .unwrap();
    assert_eq!(actual, (bodies, usages));
}

fn page_request(limit: u16, cursor: Option<StructureReceiptCursor>) -> StructureReceiptPageRequest {
    StructureReceiptPageRequest {
        limit,
        cursor,
        ..Default::default()
    }
}

fn setup(conn: &Connection) -> StructureReceiptScope {
    runner::run_all(conn).unwrap();
    conn.execute_batch(
        "INSERT INTO cases(id,name) VALUES('case-a','A'),('case-b','B');
         INSERT INTO data_sources(id,case_id,name,kind,source_path) VALUES
         ('source-a','case-a','A','raw','source-a.raw'),
         ('parent-a','case-a','Parent','raw','parent-a.raw'),
         ('source-b','case-b','B','raw','source-b.raw');",
    )
    .unwrap();
    let revisions = SourceRevisionRepo::new(conn);
    let source = revisions
        .bind("case-a", "source-a", &content(), false)
        .unwrap();
    revisions
        .bind("case-a", "parent-a", &content(), false)
        .unwrap();
    revisions
        .bind("case-b", "source-b", &content(), false)
        .unwrap();
    let owner = RunOwner {
        key: RunKey {
            case_id: "case-a".into(),
            run_id: "run-a".into(),
        },
        attempt_id: "attempt-a".into(),
        owner_id: "owner-a".into(),
    };
    register_run(conn, &owner);
    let runs = StructureRunRepo::new(conn);
    runs.transition(&owner, RunState::Queued, RunState::Running)
        .unwrap();
    StructureReceiptScope {
        owner,
        source_revision: source,
    }
}

fn content() -> SourceRevisionContent {
    SourceRevisionContent::captured(
        AcquisitionId("acquisition-a".into()),
        INPUT.len() as u64,
        None,
        hex::encode(Sha256::digest(INPUT)),
    )
}

fn range(conn: &Connection, scope: &StructureReceiptScope, target: &str) -> StoredStructureReceipt {
    let dependencies = SourceRevisionRepo::new(conn)
        .dependency_revisions(&scope.source_revision)
        .unwrap();
    let scope_hash = canonical_identity_digest("source-read-scope-v1", &dependencies).unwrap();
    let generation = format!(
        "verified-physical-revision:{}",
        scope.source_revision.revision
    );
    let ranges = ByteRangeSet::full(INPUT.len() as u64).unwrap();
    let attempt = StructureAttemptRef {
        attempt_id: scope.owner.attempt_id.clone(),
        owner: scope.owner.owner_id.clone(),
    };
    let id = VerificationReceiptIdentity {
        scope: &scope_hash,
        generation: &generation,
        target,
        ranges: &ranges,
        adapter: "registered-source/1",
        policy: "registered-read/1",
        verification: ReadVerification::ContentDigest,
        expected: None,
        attempt: &attempt,
    }
    .id()
    .unwrap();
    StoredStructureReceipt::Range(VerificationReceipt {
        id,
        source_revision: scope.source_revision.clone(),
        dependency_revisions: dependencies,
        scope_fingerprint: scope_hash,
        generation_identity: generation,
        target_fingerprint: target.into(),
        adapter_version: "registered-source/1".into(),
        policy_version: "registered-read/1".into(),
        bytes_verified: INPUT.len() as u64,
        ranges,
        output_sha256: hex::encode(Sha256::digest(INPUT)),
        expected_sha256: None,
        verification: ReadVerification::ContentDigest,
        attempt,
        native_trace: None,
    })
}

fn snapshot(
    conn: &Connection,
    scope: &StructureReceiptScope,
    target: &str,
) -> StoredStructureReceipt {
    let StoredStructureReceipt::Range(range) = range(conn, scope, target) else {
        unreachable!()
    };
    StoredStructureReceipt::Snapshot(
        SnapshotAnalysisReceipt::new(
            range.source_revision,
            range.dependency_revisions,
            target.into(),
            BTreeSet::from(["capability-a@1".into()]),
            range.generation_identity,
            range.scope_fingerprint,
            hex::encode(Sha256::digest(serde_json::to_vec(&content()).unwrap())),
            range.attempt,
            "guest-linux/1".into(),
            "structure-runtime-v1".into(),
        )
        .unwrap(),
    )
}

fn disk_case() -> (tempfile::TempDir, PathBuf, StructureReceiptScope) {
    let root =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/test-structure-receipts");
    std::fs::create_dir_all(&root).unwrap();
    let directory = tempfile::tempdir_in(root).unwrap();
    let path = directory.path().join("app.db");
    let conn = open_or_create(&path).unwrap();
    let scope = setup(&conn);
    (directory, path, scope)
}

#[test]
fn both_receipt_variants_keep_natural_ids_and_complete_bodies_across_reopen() {
    let (_directory, path, scope) = disk_case();
    let conn = open_existing(&path).unwrap();
    let receipts = [
        range(&conn, &scope, "range-target"),
        snapshot(&conn, &scope, "metadata-target"),
    ];
    let repo = StructureReceiptRepo::new(&conn);
    for receipt in &receipts {
        assert!(repo.insert(&scope, receipt).unwrap());
        assert!(!repo.insert(&scope, receipt).unwrap());
    }
    assert_eq!(receipts[0].id().len(), 64);
    assert!(receipts[1]
        .id()
        .starts_with("snapshot-analysis-receipt-v1-"));
    drop(conn);
    let conn = open_existing(&path).unwrap();
    for receipt in &receipts {
        assert_stored(&conn, &scope, receipt);
    }
}

#[test]
fn same_natural_id_with_different_output_cannot_replace_the_first_body() {
    let conn = open_in_memory().unwrap();
    let scope = setup(&conn);
    let receipt = range(&conn, &scope, "target");
    let repo = StructureReceiptRepo::new(&conn);
    repo.insert(&scope, &receipt).unwrap();
    let mut changed = receipt.clone();
    let StoredStructureReceipt::Range(body) = &mut changed else {
        unreachable!()
    };
    body.output_sha256 = hex::encode(Sha256::digest(b"different actual output"));
    changed.validate().unwrap();
    assert_eq!(changed.id(), receipt.id());
    assert!(matches!(
        repo.insert(&scope, &changed),
        Err(StructureReceiptError::Conflict)
    ));
    assert_stored(&conn, &scope, &receipt);
}

#[test]
fn case_source_attempt_and_owner_bindings_are_required_for_writes_and_reads() {
    let conn = open_in_memory().unwrap();
    let scope = setup(&conn);
    let receipt = range(&conn, &scope, "target");
    let repo = StructureReceiptRepo::new(&conn);
    repo.insert(&scope, &receipt).unwrap();
    for field in ["case", "source", "attempt", "owner", "run"] {
        let mut other = scope.clone();
        match field {
            "case" => {
                other.owner.key.case_id = "case-b".into();
                other.source_revision.case_id = "case-b".into();
            }
            "source" => other.source_revision.source_id = "parent-a".into(),
            "attempt" => other.owner.attempt_id = "other-attempt".into(),
            "owner" => other.owner.owner_id = "other-owner".into(),
            _ => other.owner.key.run_id = "other-run".into(),
        }
        assert!(repo.get(&other, receipt.id()).unwrap().is_none());
        if field != "source" {
            assert!(repo
                .get_for_run(&other.owner, receipt.id())
                .unwrap()
                .is_none());
        }
        assert!(repo.insert(&other, &receipt).is_err());
        let new_receipt = range(&conn, &scope, field);
        assert!(repo.insert(&other, &new_receipt).is_err());
    }
}

#[test]
fn dependencies_must_equal_the_complete_current_source_closure() {
    let conn = open_in_memory().unwrap();
    let scope = setup(&conn);
    let old = range(&conn, &scope, "before-parent-binding");
    let parent = SourceRevisionRepo::new(&conn)
        .current("case-a", "parent-a")
        .unwrap()
        .0;
    SourceRevisionRepo::new(&conn)
        .bind_inputs("case-a", "source-a", &[parent])
        .unwrap();
    let repo = StructureReceiptRepo::new(&conn);
    assert!(matches!(
        repo.insert(&scope, &old),
        Err(StructureReceiptError::StaleDependencies)
    ));
    let complete = snapshot(&conn, &scope, "complete-closure");
    assert_eq!(complete.dependency_revisions().len(), 2);
    repo.insert(&scope, &complete).unwrap();
    let pending = range(&conn, &scope, "stale-parent");
    let mut replacement = content();
    replacement.acquisition_id = AcquisitionId("replacement".into());
    SourceRevisionRepo::new(&conn)
        .bind("case-a", "parent-a", &replacement, true)
        .unwrap();
    assert!(repo.insert(&scope, &pending).is_err());
    assert_stored(&conn, &scope, &complete);
}

#[test]
fn retry_revokes_new_writes_by_the_previous_owner_and_preserves_history() {
    let conn = open_in_memory().unwrap();
    let scope = setup(&conn);
    let recorded = range(&conn, &scope, "recorded");
    let pending = snapshot(&conn, &scope, "uncommitted");
    let repo = StructureReceiptRepo::new(&conn);
    repo.insert(&scope, &recorded).unwrap();
    let runs = StructureRunRepo::new(&conn);
    runs.transition(&scope.owner, RunState::Running, RunState::Interrupted)
        .unwrap();
    let mut next = scope.clone();
    next.owner.attempt_id = "attempt-b".into();
    next.owner.owner_id = "owner-b".into();
    runs.retry(&scope.owner, RunState::Interrupted, &next.owner)
        .unwrap();
    runs.transition(&next.owner, RunState::Queued, RunState::Running)
        .unwrap();
    assert!(matches!(
        repo.insert(&scope, &pending),
        Err(StructureReceiptError::LostOwner)
    ));
    assert!(!repo.insert(&scope, &recorded).unwrap());
    assert_stored(&conn, &scope, &recorded);
    assert!(repo.get(&next, recorded.id()).unwrap().is_none());
    repo.insert(&next, &snapshot(&conn, &next, "new-attempt"))
        .unwrap();
}

#[test]
fn transaction_entry_points_have_explicit_boundaries_and_rollback_is_atomic() {
    let conn = open_in_memory().unwrap();
    let scope = setup(&conn);
    let receipt = range(&conn, &scope, "target");
    assert!(StructureReceiptRepo::new(&conn)
        .insert_in_transaction(&scope, &receipt)
        .is_err());
    {
        let tx = Transaction::new_unchecked(&conn, TransactionBehavior::Immediate).unwrap();
        let repo = StructureReceiptRepo::new(&tx);
        assert!(repo.insert(&scope, &receipt).is_err());
        assert!(repo.insert_in_transaction(&scope, &receipt).unwrap());
        assert!(!repo.insert_in_transaction(&scope, &receipt).unwrap());
        assert_stored(&tx, &scope, &receipt);
        tx.rollback().unwrap();
    }
    assert!(StructureReceiptRepo::new(&conn)
        .get(&scope, receipt.id())
        .unwrap()
        .is_none());
    let tx = Transaction::new_unchecked(&conn, TransactionBehavior::Immediate).unwrap();
    StructureReceiptRepo::new(&tx)
        .insert_in_transaction(&scope, &receipt)
        .unwrap();
    tx.commit().unwrap();
    assert_stored(&conn, &scope, &receipt);
}

#[test]
fn sql_update_delete_and_replace_are_rejected_with_recursive_triggers_disabled() {
    let conn = open_in_memory().unwrap();
    let scope = setup(&conn);
    let receipt = range(&conn, &scope, "target");
    StructureReceiptRepo::new(&conn)
        .insert(&scope, &receipt)
        .unwrap();
    start_another_run(&conn, &scope, "run-b");
    conn.pragma_update(None, "recursive_triggers", false)
        .unwrap();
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
    assert_stored(&conn, &scope, &receipt);
    assert_counts(&conn, 1, 1);
}

#[test]
fn two_runs_reuse_each_immutable_body_with_independent_idempotent_bindings() {
    let conn = open_in_memory().unwrap();
    let first = setup(&conn);
    let second = start_another_run(&conn, &first, "run-b");
    let receipts = [
        range(&conn, &first, "range"),
        snapshot(&conn, &first, "snapshot"),
    ];
    let repo = StructureReceiptRepo::new(&conn);
    for receipt in &receipts {
        assert!(repo.insert(&first, receipt).unwrap());
        assert!(repo
            .get_for_run(&second.owner, receipt.id())
            .unwrap()
            .is_none());
        assert!(repo.insert(&second, receipt).unwrap());
        assert!(!repo.insert(&first, receipt).unwrap());
        assert!(!repo.insert(&second, receipt).unwrap());
        assert_stored(&conn, &first, receipt);
        assert_stored(&conn, &second, receipt);
    }
    for scope in [&first, &second] {
        assert_eq!(
            repo.list(scope, Default::default()).unwrap().entries,
            receipts
        );
    }
    assert_counts(&conn, 2, 4);
}

#[test]
fn native_lookup_returns_one_body_and_all_its_recorded_run_scopes() {
    let conn = open_in_memory().unwrap();
    let first = setup(&conn);
    let second = start_another_run(&conn, &first, "run-b");
    let repo = StructureReceiptRepo::new(&conn);
    for receipt in [
        range(&conn, &first, "range"),
        snapshot(&conn, &first, "snapshot"),
    ] {
        assert!(repo.get_native("case-a", receipt.id()).unwrap().is_none());
        repo.insert(&first, &receipt).unwrap();
        repo.insert(&second, &receipt).unwrap();
        assert_eq!(
            repo.get_native("case-a", receipt.id()).unwrap(),
            Some(receipt.clone())
        );
        let page = repo
            .list_run_scopes("case-a", receipt.id(), Default::default())
            .unwrap();
        assert_eq!(page.entries, [first.clone(), second.clone()]);
        assert!(page.next_cursor.is_none());
        assert!(repo.get_native("case-b", receipt.id()).unwrap().is_none());
        let foreign = repo
            .list_run_scopes("case-b", receipt.id(), Default::default())
            .unwrap();
        assert!(foreign.entries.is_empty());
        assert_eq!(foreign.high_water, 0);
    }
    for invalid in ["", " ", "case\n"] {
        assert!(repo.get_native(invalid, "receipt").is_err());
        assert!(repo.get_native("case-a", invalid).is_err());
    }
    assert_counts(&conn, 2, 4);
}

#[test]
fn run_scope_pages_pin_the_receipt_and_high_water_across_new_associations() {
    let conn = open_in_memory().unwrap();
    let first = setup(&conn);
    let second = start_another_run(&conn, &first, "run-b");
    let receipt = range(&conn, &first, "shared");
    let repo = StructureReceiptRepo::new(&conn);
    repo.insert(&first, &receipt).unwrap();
    repo.insert(&second, &receipt).unwrap();
    let page = repo
        .list_run_scopes(
            "case-a",
            receipt.id(),
            StructureReceiptRunPageRequest {
                limit: 1,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(page.entries.as_slice(), std::slice::from_ref(&first));
    let cursor = page.next_cursor.unwrap();
    let third = start_another_run(&conn, &first, "run-c");
    repo.insert(&third, &receipt).unwrap();
    let next = repo
        .list_run_scopes(
            "case-a",
            receipt.id(),
            StructureReceiptRunPageRequest {
                cursor: Some(cursor.clone()),
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(next.entries.as_slice(), std::slice::from_ref(&second));
    assert_eq!(next.high_water, page.high_water);
    assert!(next.next_cursor.is_none());
    assert_eq!(
        repo.list_run_scopes("case-a", receipt.id(), Default::default())
            .unwrap()
            .entries,
        [first, second, third]
    );
    for (case_id, receipt_id) in [("case-b", receipt.id()), ("case-a", "other-receipt")] {
        assert!(matches!(
            repo.list_run_scopes(
                case_id,
                receipt_id,
                StructureReceiptRunPageRequest {
                    cursor: Some(cursor.clone()),
                    ..Default::default()
                }
            ),
            Err(StructureReceiptError::InvalidCursor)
        ));
    }
    for field in ["highWater", "afterSequence"] {
        let mut wire = serde_json::to_value(&cursor).unwrap();
        wire[field] = json!(u64::MAX);
        let invalid = serde_json::from_value::<StructureReceiptRunCursor>(wire).unwrap();
        assert!(matches!(
            repo.list_run_scopes(
                "case-a",
                receipt.id(),
                StructureReceiptRunPageRequest {
                    cursor: Some(invalid),
                    ..Default::default()
                }
            ),
            Err(StructureReceiptError::InvalidCursor)
        ));
    }
}

#[test]
fn run_scope_page_limits_apply_to_the_returned_scopes_without_copying_native_bodies() {
    let conn = open_in_memory().unwrap();
    let first = setup(&conn);
    let second = start_another_run(&conn, &first, "run-b");
    let receipt = range(&conn, &first, "shared");
    let repo = StructureReceiptRepo::new(&conn);
    repo.insert(&first, &receipt).unwrap();
    repo.insert(&second, &receipt).unwrap();
    for (limit, max_bytes) in [
        (0, 1),
        (513, 1),
        (1, 0),
        (1, MAX_STRUCTURE_RECEIPT_PAGE_BYTES + 1),
        (1, 1),
    ] {
        assert!(repo
            .list_run_scopes(
                "case-a",
                receipt.id(),
                StructureReceiptRunPageRequest {
                    limit,
                    max_bytes,
                    cursor: None,
                }
            )
            .is_err());
    }
    let page = repo
        .list_run_scopes(
            "case-a",
            receipt.id(),
            StructureReceiptRunPageRequest {
                limit: 512,
                max_bytes: (serde_json::to_vec(&first).unwrap().len() + 128) as u32,
                cursor: None,
            },
        )
        .unwrap();
    assert_eq!(page.entries, [first]);
    let next = repo
        .list_run_scopes(
            "case-a",
            receipt.id(),
            StructureReceiptRunPageRequest {
                cursor: page.next_cursor,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(next.entries, [second]);
    assert!(next.next_cursor.is_none());
    assert_counts(&conn, 1, 2);
}

#[test]
fn an_existing_body_requires_the_new_run_to_have_an_active_owner() {
    let conn = open_in_memory().unwrap();
    let first = setup(&conn);
    let receipt = range(&conn, &first, "shared");
    let repo = StructureReceiptRepo::new(&conn);
    repo.insert(&first, &receipt).unwrap();
    let mut second = first.clone();
    second.owner.key.run_id = "run-b".into();
    register_run(&conn, &second.owner);
    assert!(matches!(
        repo.insert(&second, &receipt),
        Err(StructureReceiptError::LostOwner)
    ));
    assert!(raw_run_binding(&conn, &second, receipt.id()).is_err());
    assert_counts(&conn, 1, 1);
    let runs = StructureRunRepo::new(&conn);
    runs.transition(&second.owner, RunState::Queued, RunState::Running)
        .unwrap();
    assert!(repo.insert(&second, &receipt).unwrap());
    runs.transition(&second.owner, RunState::Running, RunState::Interrupted)
        .unwrap();
    assert!(!repo.insert(&second, &receipt).unwrap());
    assert_counts(&conn, 1, 2);
}

#[test]
fn another_run_cannot_record_a_different_body_under_the_existing_native_id() {
    let conn = open_in_memory().unwrap();
    let first = setup(&conn);
    let second = start_another_run(&conn, &first, "run-b");
    let receipt = range(&conn, &first, "shared");
    let repo = StructureReceiptRepo::new(&conn);
    repo.insert(&first, &receipt).unwrap();
    let mut changed = receipt.clone();
    let StoredStructureReceipt::Range(body) = &mut changed else {
        unreachable!()
    };
    body.output_sha256 = hex::encode(Sha256::digest(b"different output"));
    changed.validate().unwrap();
    assert_eq!(changed.id(), receipt.id());
    assert!(matches!(
        repo.insert(&second, &changed),
        Err(StructureReceiptError::Conflict)
    ));
    assert!(repo
        .get_for_run(&second.owner, receipt.id())
        .unwrap()
        .is_none());
    assert_stored(&conn, &first, &receipt);
    assert_counts(&conn, 1, 1);
    assert!(repo.insert(&second, &receipt).unwrap());
    assert_stored(&conn, &second, &receipt);
    assert_counts(&conn, 1, 2);
}

#[test]
fn a_reused_body_must_still_match_the_complete_current_dependency_closure() {
    let conn = open_in_memory().unwrap();
    let first = setup(&conn);
    let second = start_another_run(&conn, &first, "run-b");
    let receipt = range(&conn, &first, "shared");
    let repo = StructureReceiptRepo::new(&conn);
    repo.insert(&first, &receipt).unwrap();
    let revisions = SourceRevisionRepo::new(&conn);
    let parent = revisions.current("case-a", "parent-a").unwrap().0;
    revisions
        .bind_inputs("case-a", "source-a", &[parent])
        .unwrap();
    assert!(matches!(
        repo.insert(&second, &receipt),
        Err(StructureReceiptError::StaleDependencies)
    ));
    assert_stored(&conn, &first, &receipt);
    assert!(!repo.insert(&first, &receipt).unwrap());
    assert_counts(&conn, 1, 1);
    let complete = range(&conn, &first, "complete-dependencies");
    repo.insert(&first, &complete).unwrap();
    let mut replacement = content();
    replacement.acquisition_id = AcquisitionId("parent-replacement".into());
    revisions
        .bind("case-a", "parent-a", &replacement, true)
        .unwrap();
    assert!(repo.insert(&second, &complete).is_err());
    assert!(raw_run_binding(&conn, &second, complete.id()).is_err());
    assert_stored(&conn, &first, &complete);
    assert_counts(&conn, 2, 2);
}

#[test]
fn rolling_back_a_new_run_binding_keeps_the_shared_body_and_earlier_binding() {
    let conn = open_in_memory().unwrap();
    let first = setup(&conn);
    let second = start_another_run(&conn, &first, "run-b");
    let receipt = snapshot(&conn, &first, "shared");
    let repo = StructureReceiptRepo::new(&conn);
    repo.insert(&first, &receipt).unwrap();
    {
        let tx = Transaction::new_unchecked(&conn, TransactionBehavior::Immediate).unwrap();
        assert!(StructureReceiptRepo::new(&tx)
            .insert_in_transaction(&second, &receipt)
            .unwrap());
        assert_counts(&tx, 1, 2);
        tx.rollback().unwrap();
    }
    assert_stored(&conn, &first, &receipt);
    assert!(repo
        .get_for_run(&second.owner, receipt.id())
        .unwrap()
        .is_none());
    assert_counts(&conn, 1, 1);
}

#[test]
fn pagination_high_water_uses_run_bindings_even_when_bodies_were_recorded_earlier() {
    let conn = open_in_memory().unwrap();
    let first = setup(&conn);
    let second = start_another_run(&conn, &first, "run-b");
    let receipts = [
        range(&conn, &first, "one"),
        range(&conn, &first, "two"),
        snapshot(&conn, &first, "three"),
    ];
    let repo = StructureReceiptRepo::new(&conn);
    for receipt in &receipts {
        repo.insert(&first, receipt).unwrap();
    }
    for receipt in &receipts[..2] {
        repo.insert(&second, receipt).unwrap();
    }
    let page = repo.list(&second, page_request(1, None)).unwrap();
    assert_eq!(page.entries, [receipts[0].clone()]);
    assert!(repo.insert(&second, &receipts[2]).unwrap());
    let next = repo
        .list(&second, page_request(1, page.next_cursor))
        .unwrap();
    assert_eq!(next.entries, [receipts[1].clone()]);
    assert_eq!(next.high_water, page.high_water);
    assert!(next.next_cursor.is_none());
    assert_eq!(
        repo.list(&second, Default::default()).unwrap().entries,
        receipts
    );
    assert_counts(&conn, 3, 6);
}

#[test]
fn shared_receipt_bodies_and_all_run_bindings_survive_source_and_case_deletion() {
    let conn = open_in_memory().unwrap();
    let first = setup(&conn);
    let second = start_another_run(&conn, &first, "run-b");
    let receipts = [
        range(&conn, &first, "range"),
        snapshot(&conn, &first, "snapshot"),
    ];
    let repo = StructureReceiptRepo::new(&conn);
    for receipt in &receipts {
        repo.insert(&first, receipt).unwrap();
        repo.insert(&second, receipt).unwrap();
    }
    let mut third = first.clone();
    third.owner.key.run_id = "run-c".into();
    register_run(&conn, &third.owner);
    StructureRunRepo::new(&conn)
        .transition(&third.owner, RunState::Queued, RunState::Running)
        .unwrap();
    DataSourceRepo::new(&conn)
        .delete_cascade_with_audit(
            &DataSourceId(first.source_revision.source_id.clone()),
            r#"{"storageDisposition":"notPresent"}"#,
        )
        .unwrap();
    for receipt in &receipts {
        assert!(repo.insert(&third, receipt).is_err());
        assert!(raw_run_binding(&conn, &third, receipt.id()).is_err());
    }
    CaseRepo::new(&conn)
        .delete(&CaseId(first.owner.key.case_id.clone()))
        .unwrap();
    for scope in [&first, &second] {
        for receipt in &receipts {
            assert_stored(&conn, scope, receipt);
        }
        assert_eq!(
            repo.list(scope, Default::default()).unwrap().entries,
            receipts
        );
    }
    for receipt in &receipts {
        assert_eq!(
            repo.get_native("case-a", receipt.id()).unwrap(),
            Some(receipt.clone())
        );
        assert_eq!(
            repo.list_run_scopes("case-a", receipt.id(), Default::default())
                .unwrap()
                .entries,
            [first.clone(), second.clone()]
        );
    }
    assert_counts(&conn, 2, 4);
}

#[test]
fn audited_source_deletion_preserves_both_receipts_and_the_existing_page_snapshot() {
    let conn = open_in_memory().unwrap();
    let scope = setup(&conn);
    let receipts = [
        range(&conn, &scope, "range"),
        snapshot(&conn, &scope, "metadata"),
    ];
    let pending = range(&conn, &scope, "uncommitted-before-delete");
    let repo = StructureReceiptRepo::new(&conn);
    for receipt in &receipts {
        repo.insert(&scope, receipt).unwrap();
    }
    let first = repo.list(&scope, page_request(1, None)).unwrap();
    DataSourceRepo::new(&conn)
        .delete_cascade_with_audit(
            &DataSourceId(scope.source_revision.source_id.clone()),
            r#"{"storageDisposition":"notPresent"}"#,
        )
        .unwrap();
    assert!(SourceRevisionRepo::new(&conn)
        .current("case-a", "source-a")
        .is_err());
    assert_eq!(
        AuditRepo::new(&conn)
            .count_by_action("datasource.delete")
            .unwrap(),
        1
    );
    assert!(LedgerRepo::new(&conn).verify(Some("case-a")).unwrap().valid);
    for receipt in &receipts {
        assert_stored(&conn, &scope, receipt);
    }
    let next = repo
        .list(&scope, page_request(1, first.next_cursor))
        .unwrap();
    assert_eq!(next.entries, [receipts[1].clone()]);
    assert_eq!(next.high_water, first.high_water);
    assert!(repo.insert(&scope, &pending).is_err());
    assert!(raw_insert(&conn, &scope, &pending).is_err());
}

#[test]
fn case_repository_deletion_keeps_receipt_history_without_retaining_case_or_run_rows() {
    let conn = open_in_memory().unwrap();
    let scope = setup(&conn);
    let receipts = [
        range(&conn, &scope, "range"),
        snapshot(&conn, &scope, "metadata"),
    ];
    let pending = range(&conn, &scope, "uncommitted-before-delete");
    let repo = StructureReceiptRepo::new(&conn);
    for receipt in &receipts {
        repo.insert(&scope, receipt).unwrap();
    }
    CaseRepo::new(&conn)
        .delete(&CaseId(scope.owner.key.case_id.clone()))
        .unwrap();
    assert!(CaseRepo::new(&conn)
        .find_by_id(&CaseId("case-a".into()))
        .unwrap()
        .is_none());
    assert!(StructureRunRepo::new(&conn)
        .get(&scope.owner.key)
        .unwrap()
        .is_none());
    for receipt in &receipts {
        assert_stored(&conn, &scope, receipt);
    }
    assert_eq!(
        repo.list(&scope, Default::default()).unwrap().entries,
        receipts
    );
    assert!(matches!(
        repo.insert(&scope, &pending),
        Err(StructureReceiptError::LostOwner)
    ));
    assert!(raw_insert(&conn, &scope, &pending).is_err());
}

#[test]
fn pages_pin_the_high_water_and_do_not_include_later_inserts() {
    let conn = open_in_memory().unwrap();
    let scope = setup(&conn);
    let repo = StructureReceiptRepo::new(&conn);
    let first = range(&conn, &scope, "first");
    let second = snapshot(&conn, &scope, "second");
    for receipt in [&first, &second] {
        repo.insert(&scope, receipt).unwrap();
    }
    let page = repo.list(&scope, page_request(1, None)).unwrap();
    assert_eq!(page.entries, [first]);
    let third = range(&conn, &scope, "third");
    repo.insert(&scope, &third).unwrap();
    let next = repo
        .list(&scope, page_request(1, page.next_cursor))
        .unwrap();
    assert_eq!(next.high_water, page.high_water);
    assert_eq!(next.entries, [second]);
    assert!(next.next_cursor.is_none());
    assert_eq!(
        repo.list(&scope, Default::default()).unwrap().entries.len(),
        3
    );
}

#[test]
fn byte_budget_stops_before_a_second_record_and_can_resume_without_losing_it() {
    let conn = open_in_memory().unwrap();
    let scope = setup(&conn);
    let repo = StructureReceiptRepo::new(&conn);
    let first = range(&conn, &scope, "first");
    let second = snapshot(&conn, &scope, "second");
    for receipt in [&first, &second] {
        repo.insert(&scope, receipt).unwrap();
    }
    let request = StructureReceiptPageRequest {
        limit: 512,
        max_bytes: (serde_json::to_string(&first).unwrap().len() + 128) as u32,
        cursor: None,
    };
    let page = repo.list(&scope, request).unwrap();
    assert_eq!(page.entries, [first]);
    let next = repo
        .list(&scope, page_request(512, page.next_cursor))
        .unwrap();
    assert_eq!(next.entries, [second]);
    assert!(next.next_cursor.is_none());
}

#[test]
fn pagination_limits_and_cross_scope_or_invalid_cursors_are_rejected() {
    let conn = open_in_memory().unwrap();
    let scope = setup(&conn);
    let repo = StructureReceiptRepo::new(&conn);
    repo.insert(&scope, &range(&conn, &scope, "one")).unwrap();
    repo.insert(&scope, &snapshot(&conn, &scope, "two"))
        .unwrap();
    for (limit, max_bytes) in [
        (0, 1),
        (513, 1),
        (1, 0),
        (1, MAX_STRUCTURE_RECEIPT_PAGE_BYTES + 1),
        (1, 1),
    ] {
        let request = StructureReceiptPageRequest {
            limit,
            max_bytes,
            cursor: None,
        };
        assert!(repo.list(&scope, request).is_err());
    }
    let first = repo.list(&scope, page_request(1, None)).unwrap();
    let cursor = first.next_cursor.unwrap();
    for pointer in ["/scope/owner/ownerId", "/scope/sourceRevision/sourceId"] {
        let mut wire = serde_json::to_value(&cursor).unwrap();
        *wire.pointer_mut(pointer).unwrap() = json!("different");
        let cursor = serde_json::from_value::<StructureReceiptCursor>(wire).unwrap();
        assert!(matches!(
            repo.list(&scope, page_request(128, Some(cursor))),
            Err(StructureReceiptError::InvalidCursor)
        ));
    }
    for field in ["highWater", "afterSequence"] {
        let mut wire = serde_json::to_value(&cursor).unwrap();
        wire[field] = json!(u64::MAX);
        let cursor = serde_json::from_value::<StructureReceiptCursor>(wire).unwrap();
        assert!(repo.list(&scope, page_request(128, Some(cursor))).is_err());
    }
    let request = StructureReceiptPageRequest {
        limit: MAX_STRUCTURE_RECEIPT_PAGE_ROWS,
        max_bytes: MAX_STRUCTURE_RECEIPT_PAGE_BYTES,
        cursor: None,
    };
    repo.list(&scope, request).unwrap();
}

#[test]
fn persisted_revisions_above_javascript_precision_are_exact_and_old_revisions_remain_queryable() {
    let conn = open_in_memory().unwrap();
    let mut scope = setup(&conn);
    scope.source_revision.revision = 9_007_199_254_740_993;
    conn.execute(
        "INSERT INTO source_revisions(source_id,revision,content_json) VALUES(?1,?2,?3)",
        params![
            "source-a",
            scope.source_revision.revision,
            serde_json::to_string(&content()).unwrap()
        ],
    )
    .unwrap();
    let receipt = range(&conn, &scope, "exact-revision");
    let repo = StructureReceiptRepo::new(&conn);
    repo.insert(&scope, &receipt).unwrap();
    let text: String = conn
        .query_row("SELECT receipt_json FROM structure_receipts", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert!(text.contains("9007199254740993"));
    assert_stored(&conn, &scope, &receipt);
    let mut content = content();
    content.acquisition_id = AcquisitionId("next-capture".into());
    SourceRevisionRepo::new(&conn)
        .bind("case-a", "source-a", &content, true)
        .unwrap();
    assert_stored(&conn, &scope, &receipt);
}

#[test]
fn independent_connections_racing_the_same_receipt_commit_one_body() {
    let (_directory, path, scope) = disk_case();
    let conn = open_existing(&path).unwrap();
    let receipt = range(&conn, &scope, "same-target");
    drop(conn);
    let barrier = Arc::new(Barrier::new(2));
    let handles: Vec<_> = (0..2)
        .map(|_| {
            let path = path.clone();
            let scope = scope.clone();
            let receipt = receipt.clone();
            let barrier = barrier.clone();
            std::thread::spawn(move || {
                let conn = open_existing(&path).unwrap();
                conn.busy_timeout(std::time::Duration::from_secs(5))
                    .unwrap();
                barrier.wait();
                StructureReceiptRepo::new(&conn)
                    .insert(&scope, &receipt)
                    .unwrap()
            })
        })
        .collect();
    let inserted = handles
        .into_iter()
        .map(|handle| usize::from(handle.join().unwrap()))
        .sum::<usize>();
    assert_eq!(inserted, 1);
    let conn = open_existing(&path).unwrap();
    assert_stored(&conn, &scope, &receipt);
}

#[test]
fn invalid_native_ids_and_oversized_bodies_fail_without_recording_a_receipt() {
    let conn = open_in_memory().unwrap();
    let scope = setup(&conn);
    let repo = StructureReceiptRepo::new(&conn);
    let mut invalid_range = range(&conn, &scope, "target");
    let StoredStructureReceipt::Range(body) = &mut invalid_range else {
        unreachable!()
    };
    body.id = "unverified-identifier".into();
    assert!(matches!(
        repo.insert(&scope, &invalid_range),
        Err(StructureReceiptError::InvalidReceipt(_))
    ));
    let mut invalid_snapshot = snapshot(&conn, &scope, "metadata");
    let StoredStructureReceipt::Snapshot(body) = &mut invalid_snapshot else {
        unreachable!()
    };
    body.output_sha256 = hex::encode(Sha256::digest(b"different snapshot body"));
    assert!(matches!(
        repo.insert(&scope, &invalid_snapshot),
        Err(StructureReceiptError::InvalidReceipt(_))
    ));
    let mut oversized = range(&conn, &scope, "large");
    let StoredStructureReceipt::Range(body) = &mut oversized else {
        unreachable!()
    };
    body.generation_identity = "generation".repeat(40_000);
    body.id = body.canonical_id().unwrap();
    assert!(matches!(
        repo.insert(&scope, &oversized),
        Err(StructureReceiptError::Limit(_))
    ));
    assert!(repo
        .list(&scope, Default::default())
        .unwrap()
        .entries
        .is_empty());
}
