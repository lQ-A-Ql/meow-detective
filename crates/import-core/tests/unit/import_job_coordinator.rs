use super::{submit, ImportSubmission};
use persistence_sqlite::repositories::job_repo::JobRepo;

crate::native_source_test_support!();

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
