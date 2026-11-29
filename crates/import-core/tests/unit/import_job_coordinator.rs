use super::{completion, ImportOutcome};
use persistence_sqlite::repositories::job_repo::JobRepo;
use std::sync::atomic::AtomicBool;
use transport::CommandError;

crate::native_source_test_support!();

#[test]
fn committed_import_wins_a_subsequent_cancellation_request() {
    let root = tempfile::tempdir().unwrap();
    let (case, _, connection) = test_support::create_case(root.path(), "committed-import");
    let repo = JobRepo::new(&connection);
    let job = repo.create(&case.id.0, "Import").unwrap();
    repo.start(&job).unwrap();
    let outcome =
        completion::finish(&repo, &job, &AtomicBool::new(true), Ok("published".into())).unwrap();
    assert_eq!(outcome, ImportOutcome::Completed("published".into()));
    assert_eq!(repo.find_by_id(&job).unwrap().unwrap().status, "completed");
}

#[test]
fn cancellation_before_admission_finishes_the_pending_job() {
    let root = tempfile::tempdir().unwrap();
    let (case, _, connection) = test_support::create_case(root.path(), "cancel-import");
    let repo = JobRepo::new(&connection);
    let job = repo.create(&case.id.0, "Import").unwrap();
    let outcome = completion::finish(
        &repo,
        &job,
        &AtomicBool::new(false),
        Err(CommandError::cancelled("cancelled during admission")),
    )
    .unwrap();
    assert!(matches!(outcome, ImportOutcome::Cancelled(_)));
    assert_eq!(repo.find_by_id(&job).unwrap().unwrap().status, "cancelled");
}

#[test]
fn failed_import_retains_the_original_error_and_finishes_the_job() {
    let root = tempfile::tempdir().unwrap();
    let (case, _, connection) = test_support::create_case(root.path(), "failed-import");
    let repo = JobRepo::new(&connection);
    let job = repo.create(&case.id.0, "Import").unwrap();
    repo.start(&job).unwrap();
    let error = completion::finish(
        &repo,
        &job,
        &AtomicBool::new(false),
        Err(CommandError::security("source identity changed")),
    )
    .unwrap_err();
    assert_eq!(error.category, "security");
    assert_eq!(repo.find_by_id(&job).unwrap().unwrap().status, "failed");
}
