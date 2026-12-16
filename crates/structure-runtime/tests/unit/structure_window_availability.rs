use crate::tests::fixture;
use crate::tests::runs;

use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use domain::structure::{
    canonical_identity, ActivityState, ByteRange, ConflictReason, RunState, StructureGoal,
    StructureSubmission, TargetFailure, TargetSelector, TargetStatus,
};
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StoredStructureReceipt;
use persistence_sqlite::repositories::StructureReceiptRepo;
use persistence_sqlite::repositories::StructureRunRepo;

use crate::structure_runtime::{
    registered_registry, registered_source_seed, run, source_scope_id, RuntimeStart,
};

#[test]
fn revoked_retired_ranges_keep_historical_receipts_and_commit_partial_with_independent_bytes() {
    let mut fixture = fixture::Fixture::new();
    let bytes = b"acquired bytes retained through window retirement";
    let first = fixture.source("retired-source", bytes);
    let independent_bytes = b"independent acquired bytes";
    let other = fixture.source("independent-source", independent_bytes);
    let first_view = canonical_identity("registered-source-view-v1", &first).unwrap();
    let other_view = canonical_identity("registered-source-view-v1", &other).unwrap();
    let mut request = fixture.request(vec![first.clone(), other.clone()]);
    request.goals = [StructureGoal::RangeRead].into_iter().collect();
    request.resource_policy.active_work_items = 1;
    request.resource_policy.page_rows = 1;
    request.targets = (0..8)
        .map(|offset| TargetSelector::Block {
            view_id: first_view.clone(),
            range: ByteRange::new(offset, 1).unwrap(),
        })
        .collect();
    request.targets.push(TargetSelector::Block {
        view_id: other_view,
        range: ByteRange::new(0, independent_bytes.len() as u64).unwrap(),
    });
    let owner = runs::running(
        &fixture.connection,
        &request,
        "retired-source",
        "attempt",
        "owner",
    );
    let revoked = Arc::new(AtomicBool::new(false));
    let flag = revoked.clone();
    let source = first.source.clone();
    persistence_sqlite::test_fixtures::after_retired_target(
        &fixture.connection,
        &first_view,
        move || {
            if !flag.swap(true, Ordering::AcqRel) {
                source_kernel::source_runtime::invalidate_source(
                    &source.case_id,
                    &source.source_id,
                );
            }
        },
    )
    .unwrap();
    let scope = source_scope_id(&request).unwrap();
    let seeds = [&first, &other]
        .into_iter()
        .map(|capture| registered_source_seed(&fixture.connection, capture, &scope).unwrap())
        .collect();
    let registry = registered_registry().unwrap();
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let report = run(
        RuntimeStart {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            request: &request,
            submission: &submission,
            registry: &registry,
            owner: &owner,
            cancel: &Arc::new(AtomicBool::new(false)),
        },
        seeds,
        vec![],
    )
    .unwrap();
    assert!(revoked.load(Ordering::Acquire));
    assert_eq!(report.target_results.len(), 9);
    assert_eq!(
        report
            .target_results
            .iter()
            .filter(|target| target.status == TargetStatus::Verified)
            .count(),
        1
    );
    assert!(report
        .unavailable_activities
        .values()
        .any(|failure| *failure
            == TargetFailure::Conflicted {
                reason: ConflictReason::InputChanged
            }));
    assert!(report
        .unavailable_activities
        .values()
        .any(|failure| *failure == TargetFailure::RequiredDependencyFailed));
    let independent = report
        .target_results
        .iter()
        .find(|target| target.status == TargetStatus::Verified)
        .unwrap();
    let receipts = StructureReceiptRepo::new(&fixture.connection);
    let StoredStructureReceipt::Range(receipt) = receipts
        .get_for_run(&owner, independent.evidence_ids.first().unwrap())
        .unwrap()
        .unwrap()
    else {
        panic!("actual independent receipt")
    };
    assert_eq!(
        receipt.output_sha256,
        infrastructure::hashing::sha256_bytes(independent_bytes)
    );
    let runs = StructureRunRepo::new(&fixture.connection);
    let history = runs
        .list_activities(
            &owner.key,
            &owner.attempt_id,
            RunPageRequest {
                limit: 64,
                ..Default::default()
            },
        )
        .unwrap();
    let original = history
        .entries
        .iter()
        .find(|entry| {
            entry.registration.definition["subject"]["selector"]["viewId"] == first_view
                && entry.registration.definition["work"]["operationId"] == "verify-captured-range"
                && entry.registration.activity.state == ActivityState::Succeeded
        })
        .unwrap();
    let id = original
        .registration
        .activity
        .output_receipt
        .as_ref()
        .unwrap();
    let StoredStructureReceipt::Range(receipt) = receipts.get_for_run(&owner, id).unwrap().unwrap()
    else {
        panic!("historical acquired-byte receipt")
    };
    let range = receipt.ranges.ranges()[0];
    assert_eq!(
        receipt.output_sha256,
        infrastructure::hashing::sha256_bytes(&bytes[range.start() as usize..range.end() as usize])
    );
    assert!(runs
        .get_checkpoint(
            &owner.key,
            &owner.attempt_id,
            &original.registration.activity.work_key,
            id
        )
        .unwrap()
        .is_some());
    assert_eq!(
        super::super::commit_report(&mut fixture.connection, &owner, &submission, &report, false)
            .unwrap(),
        RunState::Partial
    );
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(&owner.key)
            .unwrap()
            .unwrap()
            .state,
        RunState::Partial
    );
}
