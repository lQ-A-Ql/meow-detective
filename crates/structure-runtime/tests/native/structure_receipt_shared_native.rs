use crate::fixture;

use std::sync::atomic::AtomicBool;

use domain::structure::{
    ByteRangeSet, ReadDemand, ReadIntent, ReadPriority, ReadVerification, RunKey, RunOwner,
    RunRequestEnvelope, RunState, StructureAttemptRef, StructureSubmission,
};
use evidence_access::structure_access::{verify_registered_access, RegisteredAccessRequest};
use persistence_sqlite::repositories::RunRegistration;
use persistence_sqlite::repositories::StoredStructureReceipt;
use persistence_sqlite::repositories::StructureReceiptRepo;
use persistence_sqlite::repositories::StructureReceiptScope;
use persistence_sqlite::repositories::StructureRunRepo;
use sha2::{Digest, Sha256};
use source_kernel::source_runtime::VerificationBatch;

use fixture::Fixture;

#[test]
fn independent_runs_share_one_native_receipt_body_after_two_actual_registered_reads() {
    let mut fixture = Fixture::new();
    let bytes = b"two native reads retain one receipt body and two independent run bindings";
    let capture = fixture.source("shared-receipt-source", bytes);
    let submission =
        StructureSubmission::from_registered(&fixture.request(vec![capture.clone()])).unwrap();
    let request = RunRequestEnvelope::from_json(
        "structure-submission-v1",
        submission.fingerprint().unwrap(),
        &serde_json::to_string(&submission).unwrap(),
    )
    .unwrap();
    let attempt = StructureAttemptRef {
        attempt_id: "same-attempt".into(),
        owner: "same-owner".into(),
    };
    let demand = ReadDemand::new(
        capture.source.clone(),
        format!(
            "source-revision:{}:{}",
            capture.source.source_id, capture.source.revision
        ),
        ReadIntent::ContentRead,
        ByteRangeSet::full(bytes.len() as u64).unwrap(),
        ReadPriority::Normal,
        None,
        true,
        vec!["shared-receipt-read".into()],
        ReadVerification::ContentDigest,
    )
    .unwrap()
    .with_attempt(attempt.clone())
    .unwrap();
    let expected = hex::encode(Sha256::digest(bytes));
    let cancel = AtomicBool::new(false);
    let mut recorded = Vec::new();
    for run_id in ["first-run", "second-run"] {
        let owner = RunOwner {
            key: RunKey {
                case_id: fixture.case_id.0.clone(),
                run_id: run_id.into(),
            },
            attempt_id: attempt.attempt_id.clone(),
            owner_id: attempt.owner.clone(),
        };
        let runs = StructureRunRepo::new(&fixture.connection);
        runs.create(&RunRegistration {
            owner: owner.clone(),
            client_request_key: run_id.into(),
            request: request.clone(),
            engine_version: "structure-runtime-v1".into(),
            policy_version: "structure-runtime-v1".into(),
            job_id: None,
        })
        .unwrap();
        runs.transition(&owner, RunState::Queued, RunState::Running)
            .unwrap();
        let batch = VerificationBatch::new(Some(attempt.clone())).unwrap();
        let proof = verify_registered_access(
            &fixture.connection,
            fixture.root.path(),
            RegisteredAccessRequest {
                demand: demand.clone(),
                file_id: None,
            },
            &batch,
            "registered-source/1",
            Some(&expected),
            false,
            &cancel,
        )
        .unwrap();
        proof.validate().unwrap();
        let stats = batch.stats().unwrap();
        assert_eq!(stats.verified_bytes, bytes.len() as u64);
        assert_eq!(stats.reused_receipts, 0);
        assert_eq!(proof.receipt().bytes_verified, bytes.len() as u64);
        assert_eq!(proof.receipt().output_sha256, expected);
        let receipt = StoredStructureReceipt::Range(proof.receipt().clone());
        let scope = StructureReceiptScope {
            owner: owner.clone(),
            source_revision: capture.source.clone(),
        };
        proof
            .with_case_fence(&mut fixture.connection, |connection| {
                connection.with_immediate_tx(|tx| {
                    assert!(StructureReceiptRepo::new(tx)
                        .insert_in_transaction(&scope, &receipt)
                        .unwrap());
                    Ok::<_, structure_runtime::structure_runtime::RuntimeError>(())
                })
            })
            .unwrap();
        StructureRunRepo::new(&fixture.connection)
            .transition(&owner, RunState::Running, RunState::Interrupted)
            .unwrap();
        recorded.push((scope, receipt));
    }
    assert_eq!(recorded[0].1, recorded[1].1);
    let repo = StructureReceiptRepo::new(&fixture.connection);
    let receipt_id = recorded[0].1.id();
    assert_eq!(
        repo.get_native(&fixture.case_id.0, receipt_id)
            .unwrap()
            .as_ref(),
        Some(&recorded[0].1)
    );
    let scopes = repo
        .list_run_scopes(&fixture.case_id.0, receipt_id, Default::default())
        .unwrap();
    assert_eq!(
        scopes.entries,
        [recorded[0].0.clone(), recorded[1].0.clone()]
    );
    assert!(scopes.next_cursor.is_none());
    for (scope, receipt) in &recorded {
        assert_eq!(
            repo.get(scope, receipt.id()).unwrap().as_ref(),
            Some(receipt)
        );
        assert_eq!(
            repo.get_for_run(&scope.owner, receipt.id())
                .unwrap()
                .as_ref(),
            Some(receipt)
        );
        assert_eq!(
            repo.list(scope, Default::default())
                .unwrap()
                .entries
                .as_slice(),
            std::slice::from_ref(receipt)
        );
    }
    let counts: (u64, u64) = persistence_sqlite::test_fixtures::runtime_rows(&fixture.connection)
        .map(|r| (r.receipt_bodies, r.receipt_runs))
        .unwrap();
    assert_eq!(counts, (1, 2));
}
