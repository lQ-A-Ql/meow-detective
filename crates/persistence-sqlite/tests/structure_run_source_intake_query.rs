#[allow(dead_code)]
#[path = "support/structure_run_bootstrap_fixture.rs"]
mod fixture;

use chrono::Utc;
use domain::{
    structure::{AcquisitionId, RunOwner, RunState, SourceRevisionContent, TargetFailure},
    CaseId, DataSource, DataSourceId, DataSourceKind, DataSourceProvenance,
};
use persistence_sqlite::repositories::{
    datasource_repo::DataSourceRepo, source_revision_repo::SourceRevisionRepo,
    structure_run_repo::StructureRunRepo,
};

use fixture::Fixture;

#[test]
fn source_query_matches_authorized_pending_and_failed_intakes() {
    let fixture = Fixture::new(2, false);
    fixture.register();
    let runs = StructureRunRepo::new(&fixture.connection);
    for definition in &fixture.definitions {
        let input = &definition.bootstrap.input;
        assert_eq!(
            runs.find_latest_for_source(&input.case_id, &input.source_id)
                .unwrap()
                .unwrap()
                .registration
                .owner,
            fixture.owner
        );
        assert!(runs
            .find_latest_for_source("foreign-case", &input.source_id)
            .unwrap()
            .is_none());
    }
    let failed = fixture.failed(1, TargetFailure::IoUnavailable);
    fixture.record_input(1, &failed);
    let input = &fixture.definitions[1].bootstrap.input;
    assert_eq!(
        runs.find_latest_for_source(&input.case_id, &input.source_id)
            .unwrap()
            .unwrap()
            .registration
            .owner,
        fixture.owner
    );
    let mut unauthorized = runs.get(&fixture.owner.key).unwrap().unwrap().registration;
    unauthorized.owner.key.run_id = "unauthorized-run".into();
    unauthorized.owner.attempt_id = "unauthorized-attempt".into();
    unauthorized.client_request_key = "unauthorized-request".into();
    let mut payload = unauthorized.request.payload.clone();
    let intake = payload["inputs"]
        .as_array_mut()
        .unwrap()
        .iter_mut()
        .find_map(|input| input.get_mut("intake"))
        .unwrap();
    let unauthorized_source = intake["sourceId"].as_str().unwrap().to_owned();
    intake["ticketId"] = "unregistered-ticket".into();
    let submission: domain::structure::StructureSubmission =
        serde_json::from_value(payload).unwrap();
    unauthorized.request = domain::structure::RunRequestEnvelope::from_json(
        "structure-submission-v1",
        submission.fingerprint().unwrap(),
        &serde_json::to_string(&submission).unwrap(),
    )
    .unwrap();
    runs.create(&unauthorized).unwrap();
    assert_eq!(
        runs.find_latest_for_source(&fixture.owner.key.case_id, &unauthorized_source)
            .unwrap()
            .unwrap()
            .key(),
        &fixture.owner.key
    );
    let path = fixture.root.path().join(format!("{}.raw", input.source_id));
    std::fs::write(&path, b"reacquired physical source bytes").unwrap();
    let size = std::fs::metadata(&path).unwrap().len();
    DataSourceRepo::new(&fixture.connection)
        .insert_with_storage(
            &CaseId(input.case_id.clone()),
            &DataSource {
                id: DataSourceId(input.source_id.clone()),
                name: "Reacquired input".into(),
                kind: DataSourceKind::Raw,
                source_path: path,
                imported_at: Utc::now(),
                provenance: DataSourceProvenance::unknown(),
            },
            &persistence_source::control::source_storage(&input.source_id, None, None),
        )
        .unwrap();
    let revisions = SourceRevisionRepo::new(&fixture.connection);
    let mut content = SourceRevisionContent::observed(input.acquisition_id.clone(), size, None);
    revisions
        .bind(&input.case_id, &input.source_id, &content, false)
        .unwrap();
    assert_eq!(
        runs.find_latest_for_source(&input.case_id, &input.source_id)
            .unwrap()
            .unwrap()
            .key(),
        &fixture.owner.key
    );
    content.acquisition_id = AcquisitionId::new("replacement-failed-input-acquisition").unwrap();
    revisions
        .bind(&input.case_id, &input.source_id, &content, true)
        .unwrap();
    assert!(runs
        .find_latest_for_source(&input.case_id, &input.source_id)
        .unwrap()
        .is_none());
}

#[test]
fn source_query_checks_completed_intake_receipt_revision_across_retries() {
    let fixture = Fixture::new(1, false);
    fixture.register();
    let result = fixture.frozen(0, "capture-producer");
    fixture.record_input(0, &result);
    let capture = result.capture().unwrap();
    std::fs::remove_file(
        fixture
            .root
            .path()
            .join(format!("{}.raw", capture.source.source_id)),
    )
    .unwrap();
    let runs = StructureRunRepo::new(&fixture.connection);
    assert_eq!(
        runs.find_latest_for_source(&capture.source.case_id, &capture.source.source_id)
            .unwrap()
            .unwrap()
            .registration
            .owner,
        fixture.owner
    );
    runs.transition(&fixture.owner, RunState::Running, RunState::Interrupted)
        .unwrap();
    let next = RunOwner {
        key: fixture.owner.key.clone(),
        attempt_id: "retry-attempt".into(),
        owner_id: "retry-owner".into(),
    };
    runs.retry(&fixture.owner, RunState::Interrupted, &next)
        .unwrap();
    assert_eq!(
        runs.find_latest_for_source(&capture.source.case_id, &capture.source.source_id)
            .unwrap()
            .unwrap()
            .registration
            .owner,
        next
    );
    let revisions = SourceRevisionRepo::new(&fixture.connection);
    let (_, mut content) = revisions
        .current(&capture.source.case_id, &capture.source.source_id)
        .unwrap();
    content.acquisition_id = AcquisitionId::new("reacquired-intake-source").unwrap();
    revisions
        .bind(
            &capture.source.case_id,
            &capture.source.source_id,
            &content,
            true,
        )
        .unwrap();
    assert!(runs
        .find_latest_for_source(&capture.source.case_id, &capture.source.source_id)
        .unwrap()
        .is_none());
}

#[test]
fn source_query_newer_success_precedes_older_interrupted() {
    let fixture = Fixture::new(0, true);
    let runs = StructureRunRepo::new(&fixture.connection);
    runs.transition(&fixture.owner, RunState::Running, RunState::Interrupted)
        .unwrap();
    let mut newer = runs.get(&fixture.owner.key).unwrap().unwrap().registration;
    newer.owner.key.run_id = "newer-success".into();
    newer.owner.attempt_id = "newer-attempt".into();
    newer.owner.owner_id = "newer-owner".into();
    newer.client_request_key = "newer-request".into();
    runs.create(&newer).unwrap();
    runs.transition(&newer.owner, RunState::Queued, RunState::Running)
        .unwrap();
    runs.record_target(&newer.owner, &fixture.verified_target(fixture.full_range()))
        .unwrap();
    runs.transition(&newer.owner, RunState::Running, RunState::Succeeded)
        .unwrap();
    let capture = &fixture.content_receipt.capture;
    let selected = runs
        .find_latest_for_source(&capture.source.case_id, &capture.source.source_id)
        .unwrap()
        .unwrap();
    assert_eq!(selected.registration.owner, newer.owner);
    assert_eq!(selected.state, RunState::Succeeded);
}
