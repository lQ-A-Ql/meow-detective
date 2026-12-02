#[path = "../../structure-runtime/tests/support/structure_runtime_fixture.rs"]
mod runtime_fixture;

use std::{
    collections::BTreeSet,
    sync::{atomic::AtomicBool, Arc},
};

use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use domain::structure::{
    DigestVerification, RunOwner, RunState, SourceCaptureRef, StructureAttemptRef,
    StructureSubmission,
};
use persistence_sqlite::{
    open_existing_case_read_only,
    repositories::{
        case_repo::CaseRepo,
        source_revision_repo::SourceRevisionRepo,
        structure_receipt_repo::{
            StoredStructureReceipt, StructureReceiptRepo, StructureReceiptScope,
        },
        structure_run_repo::{RunPageRequest, StructureRunRepo},
    },
};
use source_kernel::{
    active_case::ActiveCase, source_runtime::snapshot_analysis::SnapshotAnalysisSession,
};
use structure_runtime::structure_run_query_service::{
    StructureRunQueryError, StructureRunQueryService,
};
use structure_runtime::structure_run_service::{
    execute_structure_run, submit_structure_run, StructureRunExecution,
};
use transport::dto::StructureReceiptRequestDto;

use runtime_fixture::Fixture;

const INPUT: &[u8] = b"actual historical receipt byte oracle";

fn read_case(fixture: &Fixture) -> ActiveCase {
    let meta = CaseRepo::new(&fixture.connection)
        .find_by_id(&fixture.case_id)
        .unwrap()
        .unwrap();
    ActiveCase::new(
        meta,
        fixture.root.path().to_owned(),
        open_existing_case_read_only(&fixture.root.path().join("app.db")).unwrap(),
    )
}

fn query(owner: &RunOwner, receipt_id: &str) -> StructureReceiptRequestDto {
    StructureReceiptRequestDto {
        run_id: owner.key.run_id.clone(),
        attempt_id: owner.attempt_id.clone(),
        receipt_id: receipt_id.into(),
    }
}

fn submit(fixture: &Fixture, capture: SourceCaptureRef, client_key: &str) -> RunOwner {
    let submission = StructureSubmission::from_registered(&fixture.request(vec![capture])).unwrap();
    submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        client_key,
        None,
    )
    .unwrap()
    .run
    .registration
    .owner
}

fn snapshot_receipt(
    fixture: &Fixture,
    capture: &SourceCaptureRef,
    client_key: &str,
) -> (RunOwner, String) {
    let owner = submit(fixture, capture.clone(), client_key);
    StructureRunRepo::new(&fixture.connection)
        .transition(&owner, RunState::Queued, RunState::Running)
        .unwrap();
    let proof = SnapshotAnalysisSession::acquire(
        fixture.root.path(),
        &capture.source,
        "snapshot-target".into(),
        BTreeSet::from(["snapshot-input@1".into()]),
        StructureAttemptRef {
            attempt_id: owner.attempt_id.clone(),
            owner: owner.owner_id.clone(),
        },
        "query-snapshot-verifier/1".into(),
        "query-snapshot-policy/1".into(),
    )
    .unwrap()
    .seal(&serde_json::json!({"observed": "content", "maximum": u64::MAX}))
    .unwrap();
    proof.validate().unwrap();
    let receipt = StoredStructureReceipt::Snapshot(proof.receipt().clone());
    StructureReceiptRepo::new(&fixture.connection)
        .insert(
            &StructureReceiptScope {
                owner: owner.clone(),
                source_revision: capture.source.clone(),
            },
            &receipt,
        )
        .unwrap();
    (owner, receipt.id().into())
}

#[test]
fn actual_runtime_range_receipt_is_retrieved_with_its_original_body_and_byte_digest() {
    let fixture = Fixture::new();
    let capture = fixture.source("history-raw", INPUT);
    let owner = submit(&fixture, capture, "range-query");
    assert_eq!(
        execute_structure_run(StructureRunExecution {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner: &owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap(),
        RunState::Succeeded
    );
    let targets = StructureRunRepo::new(&fixture.connection)
        .list_targets(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    let id = targets.entries[0].evidence_ids.first().unwrap();
    let stored = StructureReceiptRepo::new(&fixture.connection)
        .get_for_run(&owner, id)
        .unwrap()
        .unwrap();
    let result = StructureRunQueryService::new()
        .get_receipt(&read_case(&fixture), &query(&owner, id))
        .unwrap();
    assert_eq!(result.receipt_id, *id);
    assert_eq!(result.receipt_json, serde_json::to_string(&stored).unwrap());
    assert_eq!(
        serde_json::from_str::<StoredStructureReceipt>(&result.receipt_json).unwrap(),
        stored
    );
    let body: serde_json::Value = serde_json::from_str(&result.receipt_json).unwrap();
    assert_eq!(body["kind"], "range");
    assert_eq!(
        body["receipt"]["outputSha256"].as_str(),
        Some(infrastructure::hashing::sha256_bytes(INPUT).as_str())
    );
    assert_eq!(
        body["receipt"]["bytesVerified"].as_u64(),
        Some(INPUT.len() as u64)
    );
    assert!(!result.receipt_json.contains("sourcePath"));
    assert!(!result.receipt_json.contains("locator"));
}

#[test]
fn actual_snapshot_receipt_remains_readable_after_retry_and_source_revision_change() {
    let fixture = Fixture::new();
    let capture = fixture.source("history-snapshot", INPUT);
    let (owner, id) = snapshot_receipt(&fixture, &capture, "snapshot-query/1");
    let service = StructureRunQueryService::new();
    let active = read_case(&fixture);
    let first = service.get_receipt(&active, &query(&owner, &id)).unwrap();
    let body: serde_json::Value = serde_json::from_str(&first.receipt_json).unwrap();
    assert_eq!(body["kind"], "snapshot");
    let repository = StructureRunRepo::new(&fixture.connection);
    repository
        .transition(&owner, RunState::Running, RunState::Interrupted)
        .unwrap();
    let next = RunOwner {
        key: owner.key.clone(),
        attempt_id: "later-attempt".into(),
        owner_id: "later-owner".into(),
    };
    repository
        .retry(&owner, RunState::Interrupted, &next)
        .unwrap();
    let revisions = SourceRevisionRepo::new(&fixture.connection);
    let (_, mut content) = revisions
        .current(&fixture.case_id.0, &capture.source.source_id)
        .unwrap();
    content.metadata_identity = Some("changed-metadata".into());
    content.metadata_identity_status = DigestVerification::Recorded;
    revisions
        .bind(
            &fixture.case_id.0,
            &capture.source.source_id,
            &content,
            true,
        )
        .unwrap();
    let historical = service.get_receipt(&active, &query(&owner, &id)).unwrap();
    assert_eq!(historical, first);
    assert!(matches!(
        service.get_receipt(&active, &query(&next, &id)),
        Err(StructureRunQueryError::Unavailable)
    ));
}

#[test]
fn receipt_lookup_rejects_other_run_attempt_case_and_unknown_identity() {
    let fixture = Fixture::new();
    let capture = fixture.source("receipt-scope", INPUT);
    let (owner, id) = snapshot_receipt(&fixture, &capture, "scope-query/1");
    let other = submit(&fixture, capture, "other-query");
    let service = StructureRunQueryService::new();
    let active = read_case(&fixture);
    for (run, attempt, receipt) in [
        (&other.key.run_id, &other.attempt_id, id.as_str()),
        (&owner.key.run_id, &other.attempt_id, id.as_str()),
        (&owner.key.run_id, &owner.attempt_id, "unknown-receipt"),
    ] {
        assert!(matches!(
            service.get_receipt(
                &active,
                &StructureReceiptRequestDto {
                    run_id: run.clone(),
                    attempt_id: attempt.clone(),
                    receipt_id: receipt.into(),
                }
            ),
            Err(StructureRunQueryError::Unavailable)
        ));
    }
    let mut other_meta = active.meta.clone();
    other_meta.id = domain::CaseId("other-case".into());
    CaseRepo::new(&fixture.connection)
        .create(&other_meta)
        .unwrap();
    let other_case = ActiveCase::new(
        other_meta,
        fixture.root.path().to_owned(),
        open_existing_case_read_only(&fixture.root.path().join("app.db")).unwrap(),
    );
    assert!(matches!(
        service.get_receipt(&other_case, &query(&owner, &id)),
        Err(StructureRunQueryError::Unavailable)
    ));
}

#[test]
fn actual_snapshot_receipt_query_is_readonly_and_preserves_the_stored_body() {
    let fixture = Fixture::new();
    let capture = fixture.source("readonly-snapshot", INPUT);
    let (owner, id) = snapshot_receipt(&fixture, &capture, "readonly-query");
    let stored = StructureReceiptRepo::new(&fixture.connection)
        .get_for_run(&owner, &id)
        .unwrap()
        .unwrap();
    let active = read_case(&fixture);
    let before: u64 = active
        .connection()
        .unwrap()
        .query_row("SELECT total_changes()", [], |row| row.get(0))
        .unwrap();
    let result = StructureRunQueryService::new()
        .get_receipt(&active, &query(&owner, &id))
        .unwrap();
    result.validate().unwrap();
    assert_eq!(result.receipt_json, serde_json::to_string(&stored).unwrap());
    let after: u64 = active
        .connection()
        .unwrap()
        .query_row("SELECT total_changes()", [], |row| row.get(0))
        .unwrap();
    assert_eq!(after, before);
    assert_eq!(
        StructureReceiptRepo::new(&fixture.connection)
            .get_for_run(&owner, &id)
            .unwrap()
            .unwrap(),
        stored
    );
}
