use domain::structure::{RunOwner, RunState, StructureSubmission};
use persistence_sqlite::repositories::RunActivity;
use persistence_sqlite::repositories::RunPageRequest;
use persistence_sqlite::repositories::StructureRunRepo;
use serde_json::{json, Value};

use super::active;
use super::activity_request;
use super::prepare;
use super::run;
use super::submission;
use super::Fixture;
use structure_runtime::runs::StructureRunQueryError;
use structure_runtime::runs::StructureRunQueryService;

fn completed() -> (Fixture, RunOwner, Vec<RunActivity>) {
    let mut fixture = Fixture::new();
    let mut submission = submission(&fixture, &["schema-bootstrap"]);
    submission
        .inputs
        .push(domain::structure::StructureInputRef::Registered {
            capture: fixture.source("schema-registered", b"actual registered schema query input"),
        });
    prepare(&mut fixture, &submission);
    let (owner, state) = run(&mut fixture, &submission, "schema-query-source");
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
    let owner = structure_runtime::runs::submit_structure_run(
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
    let mut writer =
        persistence_sqlite::CaseWriteSession::open_existing(&fixture.root.path().join("app.db"))
            .unwrap();
    persistence_sqlite::test_fixtures::insert_malformed_activity_definition(
        &mut writer,
        owner,
        original,
        definition,
    )
    .unwrap();
}
