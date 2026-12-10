#[path = "../../structure-runtime/tests/support/structure_runtime_fixture.rs"]
mod structure_runtime_fixture;

use std::sync::{atomic::AtomicBool, Arc};

use app_services::structure_run_capabilities::StructureRunCapabilityPort;
use domain::{
    structure::{RunState, StructureSubmission, TargetSelector, TargetStatus},
    CaseId,
};
use persistence_sqlite::repositories::{
    structure_receipt_repo::{StoredStructureReceipt, StructureReceiptRepo},
    structure_run_repo::{RunPageRequest, StructureRunRepo},
};
use structure_runtime::structure_run_service::{
    execute_structure_run, submit_structure_run, StructureRunExecution, StructureRunServiceError,
};
use structure_runtime::structure_runtime::{registered_source_seed, source_scope_id};

use structure_runtime_fixture::Fixture;

#[test]
fn current_and_exact_selection_read_the_selected_native_capture_without_substitution() {
    let fixture = Fixture::new();
    let capture = fixture.source("selected-version", b"selected native version bytes");
    let other = fixture.source("unselected-version", b"independent native version bytes");
    let mut request = fixture.request(vec![capture.clone(), other]);
    request.goals = [domain::structure::StructureGoal::RangeRead].into();
    let seed = registered_source_seed(
        &fixture.connection,
        &capture,
        &source_scope_id(&request).unwrap(),
    )
    .unwrap();
    request.targets = vec![TargetSelector::Block {
        view_id: seed.capability.view_id.clone(),
        range: domain::structure::ByteRange::new(0, 29).unwrap(),
    }];
    for (key, version) in [
        (
            "current-version",
            domain::structure::VersionSelection::Current,
        ),
        (
            "exact-version",
            domain::structure::VersionSelection::Exact {
                view_id: seed.capability.view_id.clone(),
            },
        ),
    ] {
        request.version_selection = version.clone();
        let submission = StructureSubmission::from_registered(&request).unwrap();
        let created = submit_structure_run(
            &fixture.connection,
            &fixture.case_id,
            &submission,
            key,
            None,
        )
        .unwrap();
        let owner = &created.run.registration.owner;
        assert_eq!(
            execute_structure_run(StructureRunExecution {
                connection: &fixture.connection,
                case_root: fixture.root.path(),
                active_case_id: &fixture.case_id,
                owner,
                cancel: &Arc::new(AtomicBool::new(false)),
                capabilities: &StructureRunCapabilityPort::ordinary(),
            })
            .unwrap(),
            RunState::Succeeded
        );
        let runs = StructureRunRepo::new(&fixture.connection);
        let stored = runs.get(&owner.key).unwrap().unwrap();
        let saved: StructureSubmission =
            serde_json::from_value(stored.registration.request.payload).unwrap();
        assert_eq!(saved.version_selection, version);
        let targets = runs
            .list_targets(&owner.key, &owner.attempt_id, RunPageRequest::default())
            .unwrap();
        assert_eq!(targets.entries.len(), 1);
        let target = &targets.entries[0];
        assert_eq!(target.target_id, request.targets[0].identity().unwrap());
        assert_eq!(target.status, TargetStatus::Verified);
        let StoredStructureReceipt::Range(receipt) = StructureReceiptRepo::new(&fixture.connection)
            .get_for_run(owner, target.evidence_ids.first().unwrap())
            .unwrap()
            .unwrap()
        else {
            panic!("the selected native range must have a real receipt");
        };
        assert_eq!(receipt.source_revision, capture.source);
        assert_eq!(receipt.bytes_verified, 29);
        receipt.validate().unwrap();
    }
}

#[test]
fn actual_registered_bytes_produce_persisted_activity_definitions_events_and_target_receipts() {
    let fixture = Fixture::new();
    let capture = fixture.source("persisted-raw", b"actual raw evidence bytes");
    let request = fixture.request(vec![capture]);
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "registered-raw-request",
        None,
    )
    .unwrap();
    assert!(creation.created);
    assert_eq!(creation.run.state, RunState::Queued);
    let owner = &creation.run.registration.owner;
    let state = execute_structure_run(StructureRunExecution {
        connection: &fixture.connection,
        case_root: fixture.root.path(),
        active_case_id: &fixture.case_id,
        owner,
        cancel: &Arc::new(AtomicBool::new(false)),
        capabilities: &StructureRunCapabilityPort::ordinary(),
    })
    .unwrap();
    assert_eq!(state, RunState::Succeeded);
    let repository = StructureRunRepo::new(&fixture.connection);
    let stored = repository.get(&owner.key).unwrap().unwrap();
    assert_eq!(stored.state, RunState::Succeeded);
    let results = repository
        .list_targets(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert_eq!(results.entries.len(), 1);
    assert_eq!(results.entries[0].status, TargetStatus::Verified);
    assert_eq!(results.entries[0].evidence_ids.len(), 1);
    let receipt_id = results.entries[0].evidence_ids.first().unwrap();
    let StoredStructureReceipt::Range(receipt) = StructureReceiptRepo::new(&fixture.connection)
        .get_for_run(owner, receipt_id)
        .unwrap()
        .unwrap()
    else {
        panic!("actual byte verification must persist its range receipt");
    };
    assert_eq!(
        receipt.output_sha256,
        infrastructure::hashing::sha256_bytes(b"actual raw evidence bytes")
    );
    assert_eq!(receipt.bytes_verified, 25);
    assert!(!receipt.scope_fingerprint.is_empty());
    assert!(!receipt.generation_identity.is_empty());
    let reopened = persistence_sqlite::open_existing(&fixture.root.path().join("app.db")).unwrap();
    assert_eq!(
        StructureReceiptRepo::new(&reopened)
            .get_for_run(owner, receipt_id)
            .unwrap(),
        Some(StoredStructureReceipt::Range(receipt))
    );
    let activity_count: u64 = fixture
        .connection
        .query_row(
            "SELECT COUNT(*) FROM structure_run_activity_definitions WHERE case_id=?1 AND run_id=?2",
            rusqlite::params![fixture.case_id.0, owner.key.run_id],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(activity_count, 2);
    assert!(stored.event_sequence > activity_count);
}

#[test]
fn duplicate_registered_submission_uses_one_run_after_input_order_is_normalized() {
    let fixture = Fixture::new();
    let request = fixture.request(vec![
        fixture.source("first-raw", b"first evidence"),
        fixture.source("second-raw", b"second evidence"),
    ]);
    let submission = StructureSubmission::from_registered(&request).unwrap();
    let first = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "one-submission",
        None,
    )
    .unwrap();
    let mut reordered = submission.clone();
    reordered.inputs.reverse();
    reordered.inputs.push(submission.inputs[0].clone());
    let next = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &reordered,
        "one-submission",
        None,
    )
    .unwrap();
    assert!(!next.created);
    assert_eq!(first.run, next.run);
    reordered.resource_policy.cpu += 1;
    assert!(submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &reordered,
        "one-submission",
        None,
    )
    .is_err());
}

#[test]
fn an_unmatched_explicit_target_cannot_be_reported_as_a_successful_run() {
    let fixture = Fixture::new();
    let capture = fixture.source("selected-raw", b"targeted bytes");
    let mut request = fixture.request(vec![capture.clone()]);
    let scope = source_scope_id(&request).unwrap();
    let seed = registered_source_seed(&fixture.connection, &capture, &scope).unwrap();
    request.targets.push(TargetSelector::Block {
        view_id: seed.capability.view_id,
        range: domain::structure::ByteRange::new(0, 1).unwrap(),
    });
    request.targets.push(TargetSelector::Block {
        view_id: "unrelated-view".into(),
        range: domain::structure::ByteRange::new(0, 1).unwrap(),
    });
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &StructureSubmission::from_registered(&request).unwrap(),
        "bad-target",
        None,
    )
    .unwrap();
    assert_eq!(
        execute_structure_run(StructureRunExecution {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner: &creation.run.registration.owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap(),
        RunState::Partial
    );
    let owner = &creation.run.registration.owner;
    let targets = StructureRunRepo::new(&fixture.connection)
        .list_targets(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert_eq!(targets.entries.len(), 2);
    let verified = targets
        .entries
        .iter()
        .find(|target| target.target_id == request.targets[0].identity().unwrap())
        .unwrap();
    assert_eq!(verified.status, TargetStatus::Verified);
    assert!(!verified.evidence_ids.is_empty());
    let unmatched = targets
        .entries
        .iter()
        .find(|target| target.target_id == request.targets[1].identity().unwrap())
        .unwrap();
    assert_eq!(unmatched.status, TargetStatus::NeedsEvidence);
    assert_eq!(
        unmatched.error,
        Some(domain::structure::TargetFailure::MissingCapabilities {
            capabilities: [domain::structure::CapabilityKind::BlockRange].into(),
        })
    );
    assert!(unmatched.evidence_ids.is_empty());
    assert!(!unmatched.coverage.has_proven_portion().unwrap());
    assert_eq!(
        StructureRunRepo::new(&fixture.connection)
            .get(creation.run.key())
            .unwrap()
            .unwrap()
            .state,
        RunState::Partial
    );
}

#[test]
fn cancellation_before_execution_has_no_read_activities_and_is_persisted() {
    let fixture = Fixture::new();
    let request = fixture.request(vec![fixture.source("cancelled-raw", b"cancel me")]);
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &StructureSubmission::from_registered(&request).unwrap(),
        "cancel-before-read",
        None,
    )
    .unwrap();
    let owner = &creation.run.registration.owner;
    assert_eq!(
        execute_structure_run(StructureRunExecution {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner,
            cancel: &Arc::new(AtomicBool::new(true)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap(),
        RunState::Cancelled
    );
    let activities: u64 = fixture
        .connection
        .query_row(
            "SELECT COUNT(*) FROM structure_activities WHERE case_id=?1",
            [&fixture.case_id.0],
            |row| row.get(0),
        )
        .unwrap();
    assert_eq!(activities, 0);
}

#[test]
fn active_case_cannot_submit_or_execute_a_foreign_case_run() {
    let fixture = Fixture::new();
    let request = fixture.request(vec![fixture.source("case-raw", b"case bytes")]);
    let submission = StructureSubmission::from_registered(&request).unwrap();
    assert!(matches!(
        submit_structure_run(
            &fixture.connection,
            &CaseId("foreign".into()),
            &submission,
            "foreign",
            None
        ),
        Err(StructureRunServiceError::CaseMismatch)
    ));
    let creation = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "authorized",
        None,
    )
    .unwrap();
    assert!(matches!(
        execute_structure_run(StructureRunExecution {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &CaseId("foreign".into()),
            owner: &creation.run.registration.owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        }),
        Err(StructureRunServiceError::CaseMismatch)
    ));
}
