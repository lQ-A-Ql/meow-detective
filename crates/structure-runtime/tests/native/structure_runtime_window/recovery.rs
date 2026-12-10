use std::{
    collections::BTreeMap,
    sync::{atomic::AtomicBool, Arc},
};

use domain::structure::{
    canonical_identity, ActivityState, ByteRange, ConflictReason, DigestVerification, RunOwner,
    StructureGoal, StructureRequest, StructureSubmission, TargetFailure, TargetSelector,
    TargetStatus,
};
use persistence_sqlite::repositories::{
    source_revision_repo::SourceRevisionRepo,
    structure_run_repo::{RunPageRequest, StructureRunRepo},
};
use structure_runtime::structure_runtime::{
    registered_registry, registered_source_seed, run, source_scope_id, CapabilityEntry,
    RuntimeReport, RuntimeStart,
};

use crate::runtime_report_test_ext::RuntimeReportTestExt;
use crate::{fixture, runs};

#[test]
fn unavailable_recovered_inputs_release_their_resident_capabilities_after_each_target_window() {
    let fixture = fixture::Fixture::new();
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
    let original = execute(&fixture, &request, &owner, seed.clone());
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
    let restored = execute(&fixture, &request, &owner, seed);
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
    fixture: &fixture::Fixture,
    request: &StructureRequest,
    owner: &RunOwner,
    seed: CapabilityEntry,
) -> RuntimeReport {
    let registry = registered_registry().unwrap();
    run(
        RuntimeStart {
            connection: &fixture.connection,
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
