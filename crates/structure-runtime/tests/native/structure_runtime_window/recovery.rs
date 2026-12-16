use std::{
    collections::BTreeMap,
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{
    canonical_identity, ActivityState, ByteRange, ConflictReason, DigestVerification, RunOwner,
    StructureGoal, StructureRequest, StructureSubmission, TargetFailure, TargetSelector,
    TargetStatus,
};
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::SourceRevisionRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::structure_runtime::{
    registered_registry, registered_source_seed, run, source_scope_id, CapabilityEntry,
    RuntimeReport, RuntimeStart,
};

use crate::runtime_report_test_ext::RuntimeReportTestExt;
use crate::{fixture, runs};

#[test]
fn range_consumer_requires_its_own_published_capability_and_receipt() {
    use domain::evidence_lineage::{
        EvidenceRef, EvidenceScope, ExecutionEvidenceLink, ReceiptRef, VerificationClaim,
        VerificationKind,
    };
    use persistence_sqlite::repositories::EvidenceLineageRepo;
    use persistence_sqlite::repositories::LineageRepoError;
    use persistence_sqlite::repositories::StoredStructureReceipt;
    use persistence_sqlite::repositories::StructureReceiptRepo;

    let mut fixture = fixture::Fixture::new();
    let capture = fixture.source("range-owner", b"verified range");
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals = [StructureGoal::RangeRead].into_iter().collect();
    request.targets = vec![TargetSelector::Block {
        view_id: canonical_identity("registered-source-view-v1", &capture).unwrap(),
        range: ByteRange::new(0, 3).unwrap(),
    }];
    let connection = &fixture.connection;
    let owner = runs::running(connection, &request, "range-owner", "attempt", "owner");
    let seed =
        registered_source_seed(connection, &capture, &source_scope_id(&request).unwrap()).unwrap();
    let report = execute(&mut fixture, &request, &owner, seed);
    assert!(report.goals_complete());
    let connection = &mut fixture.connection;
    let consumer = StructureRunRepo::new(&*connection)
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap()
        .entries
        .into_iter()
        .find(|entry| {
            entry.registration.definition["work"]["operationId"] == "complete-block-target"
        })
        .unwrap()
        .registration
        .activity;
    let StoredStructureReceipt::Range(receipt) = StructureReceiptRepo::new(&*connection)
        .get_for_run(&owner, consumer.output_receipt.as_ref().unwrap())
        .unwrap()
        .unwrap()
    else {
        panic!("expected a published range receipt");
    };
    let reference = ReceiptRef::from_verification(&receipt).unwrap();
    let link = ExecutionEvidenceLink::new(
        EvidenceRef::target(reference.generation().clone(), consumer.target_id).unwrap(),
        &owner.key.run_id,
        consumer.work_key,
        receipt.attempt,
        VerificationClaim::new(
            reference,
            VerificationKind::ContentDigest,
            EvidenceScope::bytes(receipt.ranges).unwrap(),
            None,
        )
        .unwrap(),
    )
    .unwrap();
    let rollback = |transaction: &mut persistence_sqlite::CaseWriteTx<'_>,
                    remove: bool|
     -> Result<(), persistence_sqlite::DbError> {
        if remove {
            assert_eq!(
                persistence_sqlite::test_fixtures::remove_run_capability(
                    &*transaction,
                    &owner,
                    consumer.input_capability_ids.first().unwrap(),
                )
                .unwrap(),
                1
            );
            let repository = EvidenceLineageRepo::new(&*transaction);
            assert!(matches!(
                repository.record_execution_in_transaction(transaction, &link, "system"),
                Err(LineageRepoError::Binding("range proof producer"))
            ));
            assert!(repository
                .execution_link(&owner.key.case_id, link.id())
                .unwrap()
                .is_none());
        } else {
            assert!(EvidenceLineageRepo::new(&*transaction)
                .record_execution_in_transaction(transaction, &link, "system")
                .unwrap());
        }
        Err(persistence_sqlite::DbError::System(
            "rollback binding inspection".into(),
        ))
    };
    for remove in [false, true] {
        let result = connection.with_immediate_tx(|transaction| rollback(transaction, remove));
        assert!(
            matches!(result, Err(persistence_sqlite::DbError::System(message)) if message == "rollback binding inspection")
        );
    }
}

#[test]
fn unavailable_recovered_inputs_release_their_resident_capabilities_after_each_target_window() {
    let mut fixture = fixture::Fixture::new();
    let count = 25;
    let capture = fixture.source("retired-recovery", &[7; 25]);
    let mut request = fixture.request(vec![capture.clone()]);
    request.goals = [StructureGoal::RangeRead].into_iter().collect();
    let view = canonical_identity("registered-source-view-v1", &capture).unwrap();
    request.targets = (0..count)
        .map(|offset| TargetSelector::Block {
            view_id: view.clone(),
            range: ByteRange::new(offset, 1).unwrap(),
        })
        .collect();
    request.resource_policy.active_work_items = 4;
    request.resource_policy.page_rows = 1;
    let owner = runs::running(
        &fixture.connection,
        &request,
        "unavailable-window",
        "attempt",
        "owner",
    );
    let seed = registered_source_seed(
        &fixture.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    let original = execute(&mut fixture, &request, &owner, seed.clone());
    assert_eq!(original.activity_count, count * 2);
    assert!(original.goals_complete());
    let saved = receipts(&fixture, &owner);
    assert_eq!(saved.len(), (count * 2) as usize);
    drop(original);
    let revisions = SourceRevisionRepo::new(&fixture.connection);
    let (_, mut revision) = revisions
        .current(&capture.source.case_id, &capture.source.source_id)
        .unwrap();
    revision.metadata_identity = Some("changed acquisition for recovery".into());
    revision.metadata_identity_status = DigestVerification::Recorded;
    revisions
        .bind(
            &capture.source.case_id,
            &capture.source.source_id,
            &revision,
            true,
        )
        .unwrap();
    let restored = execute(&mut fixture, &request, &owner, seed);
    assert_eq!(restored.activity_count, count * 2);
    assert_eq!(restored.failed_activity_count, 0);
    assert_eq!(restored.target_results.len(), count as usize);
    assert!(restored.target_results.iter().all(|target| {
        target.status != TargetStatus::Verified && target.evidence_ids.is_empty()
    }));
    assert!(restored.target_results.iter().any(|target| {
        target.error
            == Some(TargetFailure::Conflicted {
                reason: ConflictReason::InputChanged,
            })
    }));
    assert_eq!(restored.goal_results.len(), count as usize);
    assert!(restored.goal_results.iter().all(|goal| {
        goal.status != TargetStatus::Verified
            && goal.evidence_ids.is_empty()
            && goal.error.is_some()
    }));
    assert!(restored.resident_window.peak_capabilities <= 5);
    assert!(restored.resident_window.peak_activities <= 4);
    assert!(restored.resident_window.peak_proofs <= 12);
    assert_eq!(receipts(&fixture, &owner), saved);
}

fn execute(
    fixture: &mut fixture::Fixture,
    request: &StructureRequest,
    owner: &RunOwner,
    seed: CapabilityEntry,
) -> RuntimeReport {
    let registry = registered_registry().unwrap();
    run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request,
            submission: &StructureSubmission::from_registered(request).unwrap(),
            registry: &registry,
            owner,
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        vec![seed],
        vec![],
    )
    .unwrap()
}

fn receipts(fixture: &fixture::Fixture, owner: &RunOwner) -> BTreeMap<String, String> {
    let repository = StructureRunRepo::new(&fixture.connection);
    let mut saved = BTreeMap::new();
    let mut cursor = None;
    loop {
        let page = repository
            .list_activities(
                &owner.key,
                &owner.attempt_id,
                RunPageRequest {
                    limit: 1,
                    cursor,
                    ..Default::default()
                },
            )
            .unwrap();
        for stored in page.entries {
            let activity = stored.registration.activity;
            assert_eq!(activity.state, ActivityState::Succeeded);
            let receipt = activity.output_receipt.unwrap();
            assert!(repository
                .get_checkpoint(&owner.key, &owner.attempt_id, &activity.work_key, &receipt)
                .unwrap()
                .is_some());
            saved.insert(activity.work_key, receipt);
        }
        cursor = page.next_cursor;
        if cursor.is_none() {
            return saved;
        }
    }
}
