#[path = "../../structure-runtime/tests/support/structure_runtime_fixture.rs"]
mod fixture;

use std::{
    collections::BTreeSet,
    sync::{atomic::AtomicBool, Arc},
};

use app_services::import::StructureRunCapabilityPort;
use domain::structure::{
    canonical_identity, AcquisitionId, ActivityState, ByteRange, RunState,
    StructureBootstrapSourceKind, StructureGoal, StructureInputRef, StructureIntakeRef,
    StructureSubmission, TargetSelector, TargetStatus,
};
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StructureIntakeRepo;
use persistence_sqlite::repositories::StructureIntakeState;
use persistence_sqlite::repositories::StructureReceiptRepo;
use persistence_sqlite::repositories::StructureRunControlRepo;
use persistence_sqlite::repositories::StructureRunInputRepo;
use persistence_sqlite::repositories::StructureRunRepo;
use structure_runtime::intake::prepare_structure_intake;
use structure_runtime::intake::PrepareStructureIntake;
use structure_runtime::runs::execute_structure_run;
use structure_runtime::runs::submit_structure_run;
use structure_runtime::runs::StructureRunExecution;
use structure_runtime::structure_runtime::prepare_attempt_selection;
use structure_runtime::structure_runtime::RuntimeError;

use fixture::Fixture;

#[test]
fn initial_explicit_target_verifies_registered_a_without_executing_unrelated_intake_b() {
    let mut fixture = Fixture::new();
    let bytes = b"registered source A contains the selected range";
    let capture = fixture.source("registered-a", bytes);
    let target = TargetSelector::Block {
        view_id: canonical_identity("registered-source-view-v1", &capture).unwrap(),
        range: ByteRange::new(0, bytes.len() as u64).unwrap(),
    };
    let mut request = fixture.request(vec![capture.clone()]);
    request.targets = vec![target.clone()];
    request.goals = BTreeSet::from([StructureGoal::RangeRead]);
    let mut submission = StructureSubmission::from_registered(&request).unwrap();
    let intake = StructureIntakeRef {
        case_id: fixture.case_id.0.clone(),
        ticket_id: "unrelated-b-ticket".into(),
        source_id: "unrelated-b".into(),
        acquisition_id: AcquisitionId::new("unrelated-b-acquisition").unwrap(),
    };
    submission.inputs.push(StructureInputRef::Intake {
        intake: intake.clone(),
    });
    let path = fixture.root.path().join("unrelated-b.raw");
    std::fs::write(&path, b"authorized source B").unwrap();
    prepare_structure_intake(PrepareStructureIntake {
        connection: &mut fixture.connection,
        active_case_id: &fixture.case_id,
        submission: &submission,
        input: &intake,
        source_kind: StructureBootstrapSourceKind::RawFile,
        source_path: &path,
    })
    .unwrap();
    let created = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "initial-selected-a",
        None,
    )
    .unwrap();
    std::fs::remove_file(&path).unwrap();
    let owner = &created.run.registration.owner;
    let selection = prepare_attempt_selection(&fixture.connection, owner, &submission).unwrap();
    assert_eq!(
        selection.input_source_ids,
        BTreeSet::from([capture.source.source_id.clone()])
    );
    let mut reversed = submission.clone();
    reversed.inputs.reverse();
    assert_ne!(reversed.inputs, submission.inputs);
    assert_eq!(
        prepare_attempt_selection(&fixture.connection, owner, &reversed).unwrap(),
        selection
    );
    let mut changed_budget = submission.clone();
    changed_budget.resource_policy.readers += 1;
    let mut changed_deadline = submission.clone();
    changed_deadline.resource_policy.deadline_unix_ms =
        Some((chrono::Utc::now().timestamp_millis() + 60_000) as u64);
    for changed in [changed_budget, changed_deadline] {
        changed.validate().unwrap();
        assert!(matches!(
            prepare_attempt_selection(&fixture.connection, owner, &changed),
            Err(RuntimeError::InvalidDefinition)
        ));
    }
    assert_eq!(
        execute_structure_run(StructureRunExecution {
            connection: &mut fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner,
            cancel: &Arc::new(AtomicBool::new(false)),
            capabilities: &StructureRunCapabilityPort::ordinary(),
        })
        .unwrap(),
        RunState::Succeeded
    );
    assert_eq!(
        StructureRunControlRepo::new(&fixture.connection)
            .attempt_selection(owner)
            .unwrap()
            .unwrap()
            .input_source_ids,
        selection.input_source_ids
    );
    let runs = StructureRunRepo::new(&fixture.connection);
    assert_eq!(
        runs.get(&owner.key).unwrap().unwrap().state,
        RunState::Succeeded
    );
    let result = runs
        .get_target(&owner.key, &owner.attempt_id, &target.identity().unwrap())
        .unwrap()
        .unwrap();
    assert_eq!(result.status, TargetStatus::Verified);
    assert!(result.coverage.is_complete().unwrap());
    assert!(!result.evidence_ids.is_empty());
    for receipt_id in &result.evidence_ids {
        let receipt = StructureReceiptRepo::new(&fixture.connection)
            .get_for_run(owner, receipt_id)
            .unwrap()
            .unwrap();
        assert_eq!(receipt.source_revision(), &capture.source);
    }
    let activities = runs
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    assert!(activities.next_cursor.is_none());
    assert!(!activities.entries.is_empty());
    assert!(activities.entries.iter().all(|entry| {
        entry.registration.activity.state == ActivityState::Succeeded
            && entry.registration.definition.get("kind").is_none()
    }));
    assert!(StructureRunInputRepo::new(&fixture.connection)
        .find(owner, &intake.ticket_id)
        .unwrap()
        .is_none());
    let ticket = StructureIntakeRepo::new(&fixture.connection)
        .find(&fixture.case_id.0, &intake.ticket_id)
        .unwrap()
        .unwrap();
    assert_eq!(ticket.state, StructureIntakeState::Pending);
    assert!(ticket.owner_id.is_none());
    assert!(ticket.capture.is_none());
}
