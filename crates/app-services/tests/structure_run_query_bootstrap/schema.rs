use domain::structure::{
    canonical_identity_digest, ActivityState, RunOwner, RunState, StructureSubmission,
};
use persistence_sqlite::repositories::{
    structure_activity_repo::StructureActivityRepo,
    structure_run_repo::{RunActivity, RunEvent, RunPageRequest, StructureRunRepo},
};
use rusqlite::params;
use serde_json::{json, Value};

use super::{
    active, activity_request, prepare, run, submission, Fixture, StructureRunQueryError,
    StructureRunQueryService,
};

fn completed() -> (Fixture, RunOwner, Vec<RunActivity>) {
    let fixture = Fixture::new();
    let mut submission = submission(&fixture, &["schema-bootstrap"]);
    submission
        .inputs
        .push(domain::structure::StructureInputRef::Registered {
            capture: fixture.source("schema-registered", b"actual registered schema query input"),
        });
    prepare(&fixture, &submission);
    let (owner, state) = run(&fixture, &submission, "schema-query-source");
    assert_eq!(state, RunState::Succeeded);
    let page = StructureRunRepo::new(&fixture.connection)
        .list_activities(&owner.key, &owner.attempt_id, RunPageRequest::default())
        .unwrap();
    (fixture, owner, page.entries)
}

#[test]
fn persisted_bootstrap_record_accepts_only_its_explicit_kind_through_query_api() {
    let (fixture, owner, entries) = completed();
    let original = entries
        .into_iter()
        .find(|entry| entry.registration.definition["kind"] == "source_bootstrap")
        .unwrap();
    StructureRunQueryService::new()
        .list_activities(
            &active(&fixture),
            &activity_request(&owner),
            transport::structure_runs::activity_sizing(),
        )
        .unwrap();
    let mut invalid = Vec::new();
    for kind in [json!("unknown"), Value::Null, json!(1)] {
        let mut definition = original.registration.definition.clone();
        definition["kind"] = kind;
        invalid.push(definition);
    }
    let mut absent = original.registration.definition.clone();
    absent.as_object_mut().unwrap().remove("kind");
    invalid.push(absent);
    for (index, definition) in invalid.into_iter().enumerate() {
        reject(
            &fixture,
            &owner,
            &original,
            definition,
            &format!("bootstrap-schema-{index}"),
        );
    }
}

#[test]
fn persisted_standard_activity_uses_its_strict_schema_through_query_api() {
    let (fixture, owner, entries) = completed();
    let original = entries
        .into_iter()
        .find(|entry| {
            entry.registration.definition.get("kind").is_none()
                && entry.registration.dependencies.is_empty()
        })
        .unwrap();
    StructureRunQueryService::new()
        .list_activities(
            &active(&fixture),
            &activity_request(&owner),
            transport::structure_runs::activity_sizing(),
        )
        .unwrap();
    let mut tagged = original.registration.definition.clone();
    tagged["kind"] = "source_bootstrap".into();
    let mut extra = original.registration.definition.clone();
    extra["unknownField"] = true.into();
    for (index, definition) in [tagged, extra].into_iter().enumerate() {
        reject(
            &fixture,
            &owner,
            &original,
            definition,
            &format!("standard-schema-{index}"),
        );
    }
}

fn reject(
    fixture: &Fixture,
    source_owner: &RunOwner,
    original: &RunActivity,
    definition: Value,
    client: &str,
) {
    let repository = StructureRunRepo::new(&fixture.connection);
    let submission: StructureSubmission = serde_json::from_value(
        repository
            .get(&source_owner.key)
            .unwrap()
            .unwrap()
            .registration
            .request
            .payload,
    )
    .unwrap();
    let owner = super::submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        client,
        None,
    )
    .unwrap()
    .run
    .registration
    .owner;
    repository
        .transition(&owner, RunState::Queued, RunState::Running)
        .unwrap();
    insert_malformed_definition(fixture, &owner, original, &definition);
    assert!(matches!(
        StructureRunQueryService::new().list_activities(
            &active(fixture),
            &activity_request(&owner),
            transport::structure_runs::activity_sizing()
        ),
        Err(StructureRunQueryError::InvalidStoredRecord)
    ));
    assert_eq!(
        repository.get(&owner.key).unwrap().unwrap().state,
        RunState::Running
    );
}

fn insert_malformed_definition(
    fixture: &Fixture,
    owner: &RunOwner,
    original: &RunActivity,
    definition: &Value,
) {
    let transaction = rusqlite::Transaction::new_unchecked(
        &fixture.connection,
        rusqlite::TransactionBehavior::Immediate,
    )
    .unwrap();
    let mut record = original.registration.activity.clone();
    record.run_id = owner.activity_run_id().unwrap();
    record.attempt_id = owner.attempt_id.clone();
    record.owner_id = owner.owner_id.clone();
    record.definition_sha256 =
        canonical_identity_digest("structure-activity-definition-v1", definition).unwrap();
    record.state = ActivityState::Pending;
    record.output_receipt = None;
    record.failure = None;
    StructureActivityRepo::new(&transaction)
        .insert_pending(&record)
        .unwrap();
    transaction
        .execute(
            "INSERT INTO structure_run_activity_definitions(
                case_id,run_id,work_key,definition_sha256,definition_json
             ) VALUES (?1,?2,?3,?4,?5)",
            params![
                owner.key.case_id,
                owner.key.run_id,
                record.work_key,
                record.definition_sha256,
                serde_json::to_string(definition).unwrap(),
            ],
        )
        .unwrap();
    let previous = StructureRunRepo::new(&transaction)
        .get(&owner.key)
        .unwrap()
        .unwrap()
        .event_sequence;
    let sequence = previous + 1;
    let event = RunEvent::ActivityRegistered {
        work_key: record.work_key.clone(),
    };
    assert_eq!(
        transaction
            .execute(
                "UPDATE structure_runs SET event_sequence=?5
                 WHERE case_id=?1 AND run_id=?2 AND current_attempt_id=?3
                     AND owner_id=?4 AND event_sequence=?6",
                params![
                    owner.key.case_id,
                    owner.key.run_id,
                    owner.attempt_id,
                    owner.owner_id,
                    sequence,
                    previous,
                ],
            )
            .unwrap(),
        1
    );
    transaction
        .execute(
            "INSERT INTO structure_run_events(
                case_id,run_id,sequence,attempt_id,work_key,event_json
             ) VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                owner.key.case_id,
                owner.key.run_id,
                sequence,
                owner.attempt_id,
                record.work_key,
                serde_json::to_string(&event).unwrap(),
            ],
        )
        .unwrap();
    transaction
        .execute(
            "INSERT INTO structure_run_activity_links(
                case_id,run_id,attempt_id,work_key,activity_run_id,event_sequence
             ) VALUES (?1,?2,?3,?4,?5,?6)",
            params![
                owner.key.case_id,
                owner.key.run_id,
                owner.attempt_id,
                record.work_key,
                record.run_id,
                sequence,
            ],
        )
        .unwrap();
    transaction.commit().unwrap();
    let violations: u64 = fixture
        .connection
        .query_row("SELECT COUNT(*) FROM pragma_foreign_key_check", [], |row| {
            row.get(0)
        })
        .unwrap();
    assert_eq!(violations, 0);
}
