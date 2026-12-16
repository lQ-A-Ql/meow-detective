use super::*;
use domain::structure::{RunOwner, StructureSubmission};
use structure_runtime::structure_run_service::submit_structure_run;

#[path = "../../../structure-runtime/tests/support/structure_runtime_fixture.rs"]
mod fixture;

fn owner(fixture: &fixture::Fixture) -> RunOwner {
    let source = fixture.source("projection-source", b"projection evidence");
    let submission = StructureSubmission::from_registered(&fixture.request(vec![source])).unwrap();
    submit_structure_run(
        &fixture.connection,
        &fixture.case_id,
        &submission,
        "projection-followups",
        None,
    )
    .unwrap()
    .run
    .registration
    .owner
}

#[test]
fn completion_confirms_all_captured_requests_and_preserves_new_versions() {
    let mut fixture = fixture::Fixture::new();
    let owner = owner(&fixture);
    let (pending, updated) = {
        let repository = StructureLifecycleRepo::new(&fixture.connection);
        for version in 0..257 {
            let mut attempt = owner.clone();
            attempt.key.run_id = format!("projection-{version}");
            let mut registration =
                persistence_sqlite::repositories::structure_run_repo::StructureRunRepo::new(
                    &fixture.connection,
                )
                .get(&owner.key)
                .unwrap()
                .unwrap()
                .registration;
            registration.owner = attempt.clone();
            registration.client_request_key = attempt.key.run_id.clone();
            persistence_sqlite::repositories::structure_run_repo::StructureRunRepo::new(
                &fixture.connection,
            )
            .create(&registration)
            .unwrap();
            repository
                .enqueue_followup(&attempt, "case-graph", 1)
                .unwrap();
        }
        let pending = repository
            .list_pending_followups(&fixture.case_id.0)
            .unwrap();
        assert_eq!(pending.len(), 257);
        let mut updated = owner.clone();
        updated.key.run_id = pending[0].run_id.clone();
        repository
            .enqueue_followup(&updated, "case-graph", 2)
            .unwrap();
        repository
            .enqueue_followup(&owner, "case-graph", 1)
            .unwrap();
        (pending, updated)
    };
    complete(&mut fixture.connection, &fixture.case_id.0, &pending).unwrap();
    let remaining = StructureLifecycleRepo::new(&fixture.connection)
        .list_pending_followups(&fixture.case_id.0)
        .unwrap();
    assert_eq!(remaining.len(), 2);
    assert!(remaining.iter().any(|row| row.run_id == updated.key.run_id
        && row.requested_version == 2
        && row.completed_version == 1));
    assert!(remaining
        .iter()
        .any(|row| row.run_id == owner.key.run_id && row.completed_version == 0));
}

#[test]
fn failed_completion_keeps_every_captured_request_pending() {
    let mut fixture = fixture::Fixture::new();
    let owner = owner(&fixture);
    let pending = {
        let repository = StructureLifecycleRepo::new(&fixture.connection);
        repository
            .enqueue_followup(&owner, "case-graph", 1)
            .unwrap();
        let pending = repository
            .list_pending_followups(&fixture.case_id.0)
            .unwrap();
        persistence_sqlite::test_fixtures::app_services::unit::lifecycle::reject_projection_confirmation(&fixture.connection).unwrap();
        pending
    };
    assert!(complete(&mut fixture.connection, &fixture.case_id.0, &pending).is_err());
    assert_eq!(
        StructureLifecycleRepo::new(&fixture.connection)
            .list_pending_followups(&fixture.case_id.0)
            .unwrap(),
        pending
    );
}
