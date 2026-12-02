#[path = "support/structure_import_outcome_fixture.rs"]
mod fixture;

use domain::structure::RunState;
use persistence_sqlite::repositories::job_repo::JobRepo;
use structure_runtime::structure_import_service::publish_import_outcome;

#[test]
fn committed_run_publication_wins_a_later_job_cancellation_request() {
    let fixture = fixture::Fixture::directory(false);
    let state = fixture.execute(false).unwrap();
    assert_eq!(state, RunState::Succeeded);
    assert!(JobRepo::new(&fixture.runtime.connection)
        .mark_cancelling(&fixture.job, "late cancellation request")
        .unwrap());

    publish_import_outcome(
        &fixture.runtime.connection,
        fixture.runtime.root.path(),
        &fixture.owner,
        state,
    )
    .unwrap();

    let job = fixture.job();
    assert_eq!(job.status, "completed");
    assert!(!job.partial);
    assert!(!fixture.saved_outputs().is_empty());
}
