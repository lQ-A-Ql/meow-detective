#[path = "../support/structure_runtime_fixture.rs"]
mod runtime_fixture;

use std::sync::atomic::AtomicBool;

use domain::structure::{
    AcquisitionId, RunOwner, RunState, StructureBootstrapSourceKind, StructureInputRef,
    StructureIntakeRef, StructureSubmission,
};
use persistence_sqlite::repositories::{
    structure_run_input_repo::StructureRunInputRepo,
    structure_run_repo::{RunActivity, RunPageCursor, RunPageRequest, StructureRunRepo},
};
use serde_json::{json, Value};

use crate::structure_run_service::{
    execute_structure_run, submit_structure_run, StructureRunExecution,
};
use evidence_access::structure_intake_service::{prepare_structure_intake, PrepareStructureIntake};

use super::{activity, StructureRunQueryError};
use runtime_fixture::Fixture;

fn completed() -> (Fixture, RunOwner, u64, Vec<RunActivity>) {
    let fixture = Fixture::new();
    let capture = fixture.source("mapping-registered", b"registered mapping bytes");
    let request = fixture.request(vec![capture]);
    let mut submission = StructureSubmission::from_registered(&request).unwrap();
    let input = StructureIntakeRef {
        case_id: fixture.case_id.0.clone(),
        ticket_id: "mapping-ticket".into(),
        source_id: "mapping-bootstrap".into(),
        acquisition_id: AcquisitionId::new("mapping-acquisition").unwrap(),
    };
    submission.inputs.push(StructureInputRef::Intake {
        intake: input.clone(),
    });
    let path = fixture.root.path().join("mapping-input.raw");
    std::fs::write(&path, b"actual mapping bootstrap oracle").unwrap();
    prepare_structure_intake(PrepareStructureIntake {
        connection: &fixture.connection,
        active_case_id: &fixture.case_id,
        submission: &submission,
        input: &input,
        source_kind: StructureBootstrapSourceKind::RawFile,
        source_path: &path,
    })
    .unwrap();
    let owner = submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "mapping-query",
        None,
    )
    .unwrap()
    .run
    .registration
    .owner;
    assert_eq!(
        execute_structure_run(StructureRunExecution {
            connection: &fixture.connection,
            case_root: fixture.root.path(),
            active_case_id: &fixture.case_id,
            owner: &owner,
            cancel: &AtomicBool::new(false),
        })
        .unwrap(),
        RunState::Succeeded
    );
    let page = StructureRunRepo::new(&fixture.connection)
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    (fixture, owner, page.high_water, page.entries)
}

#[test]
fn persisted_bootstrap_record_accepts_only_its_explicit_kind() {
    let (fixture, owner, high_water, entries) = completed();
    let original = entries
        .into_iter()
        .find(|entry| entry.registration.definition["kind"] == "source_bootstrap")
        .unwrap();
    activity(&fixture.connection, &owner, high_water, original.clone()).unwrap();
    for invalid_kind in [json!("unknown"), Value::Null, json!(1)] {
        let mut entry = original.clone();
        entry.registration.definition["kind"] = invalid_kind;
        assert!(matches!(
            activity(&fixture.connection, &owner, high_water, entry),
            Err(StructureRunQueryError::InvalidStoredRecord)
        ));
    }
    let mut entry = original;
    entry
        .registration
        .definition
        .as_object_mut()
        .unwrap()
        .remove("kind");
    assert!(matches!(
        activity(&fixture.connection, &owner, high_water, entry),
        Err(StructureRunQueryError::InvalidStoredRecord)
    ));
}

#[test]
fn persisted_standard_activity_uses_its_strict_schema_and_never_bootstrap_fallback() {
    let (fixture, owner, high_water, entries) = completed();
    let original = entries
        .into_iter()
        .find(|entry| entry.registration.definition.get("kind").is_none())
        .unwrap();
    activity(&fixture.connection, &owner, high_water, original.clone()).unwrap();
    let mut unknown = original.clone();
    unknown.registration.definition["kind"] = "source_bootstrap".into();
    assert!(matches!(
        activity(&fixture.connection, &owner, high_water, unknown),
        Err(StructureRunQueryError::InvalidStoredRecord)
    ));
    let mut unknown = original;
    unknown.registration.definition["unknownField"] = true.into();
    assert!(matches!(
        activity(&fixture.connection, &owner, high_water, unknown),
        Err(StructureRunQueryError::InvalidStoredRecord)
    ));
}

#[test]
fn bootstrap_snapshot_does_not_expose_input_result_after_its_event_high_water() {
    let (fixture, owner, _, entries) = completed();
    let bootstrap = entries
        .into_iter()
        .find(|entry| entry.registration.definition["kind"] == "source_bootstrap")
        .unwrap();
    let input = StructureRunInputRepo::new(&fixture.connection)
        .find_by_work(&owner, &bootstrap.registration.activity.work_key)
        .unwrap()
        .unwrap();
    let high_water = input.activity_event_sequence - 1;
    let cursor: RunPageCursor = serde_json::from_value(json!({
        "key": owner.key,
        "attemptId": owner.attempt_id,
        "kind": "activities",
        "highWater": high_water,
        "afterSequence": 0,
    }))
    .unwrap();
    let page = StructureRunRepo::new(&fixture.connection)
        .list_activities(
            &owner.key,
            &owner.attempt_id,
            RunPageRequest {
                cursor: Some(cursor),
                ..RunPageRequest::default()
            },
        )
        .unwrap();
    let historical = page
        .entries
        .into_iter()
        .find(|entry| entry.registration.activity.work_key == input.work_key)
        .unwrap();
    let dto = activity(&fixture.connection, &owner, high_water, historical).unwrap();
    assert_eq!(
        dto.state,
        transport::dto::StructureActivityStateDto::Running
    );
    assert!(dto.output_receipt.is_none());
    assert!(dto.result_json.is_none());
    assert!(dto.error_json.is_none());
}
