use super::{completion, submit, ImportOutcome, ImportSubmission};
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

#[test]
fn submission_registers_the_created_job_in_the_case_scope() {
    let root = tempfile::tempdir().unwrap();
    let (case, _, connection) = test_support::create_case(root.path(), "submitted-import");
    let tasks = source_kernel::task_runtime::TaskManager::new();
    let (sender, receiver) = std::sync::mpsc::channel();
    let job = submit(
        ImportSubmission {
            connection: &connection,
            case_id: &case.id,
            tasks: &tasks,
            kind: "Import",
            detail: "Queued source",
            events: None,
        },
        move |job, _| {
            move || {
                sender.send(job.0).unwrap();
                Ok(())
            }
        },
    )
    .unwrap();
    assert_eq!(
        receiver
            .recv_timeout(std::time::Duration::from_secs(2))
            .unwrap(),
        job
    );
    assert_eq!(
        tasks.wait_task(&job, std::time::Duration::from_secs(2)),
        Some(Ok(()))
    );
    let row = JobRepo::new(&connection)
        .find_by_id(&domain::JobId(job))
        .unwrap()
        .unwrap();
    assert_eq!(row.status, "pending");
    assert_eq!(row.detail, "Queued source");
}

#[test]
fn retired_case_rejects_submission_and_records_a_terminal_job() {
    let root = tempfile::tempdir().unwrap();
    let (case, _, connection) = test_support::create_case(root.path(), "retired-import");
    let tasks = source_kernel::task_runtime::TaskManager::new();
    tasks.retire_case_and_drain(&case.id.0, std::time::Duration::from_secs(1));
    let error = submit(
        ImportSubmission {
            connection: &connection,
            case_id: &case.id,
            tasks: &tasks,
            kind: "Import",
            detail: "Queued source",
            events: None,
        },
        |_, _| || panic!("a retired case must not execute a source import"),
    )
    .unwrap_err();
    assert_eq!(error.category, "internal");
    let status: String = connection
        .query_row("SELECT status FROM jobs", [], |row| row.get(0))
        .unwrap();
    assert_eq!(status, "failed");
}
