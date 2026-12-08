use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

use super::{submit_prepared, ImportSubmission, PreparedImport};
use persistence_sqlite::repositories::job_repo::JobRepo;

crate::native_source_test_support!();

#[test]
fn submission_registers_the_created_job_in_the_case_scope() {
    let root = tempfile::tempdir().unwrap();
    let (case, _, connection) = test_support::create_case(root.path(), "submitted-import");
    let tasks = source_kernel::task_runtime::TaskManager::new();
    let (sender, receiver) = std::sync::mpsc::channel();
    let job = submit_prepared(
        ImportSubmission {
            connection: &connection,
            case_id: &case.id,
            tasks: &tasks,
            kind: "Import",
            detail: "Queued source",
            events: None,
        },
        move |job, _| {
            let id = job.0.clone();
            Ok(PreparedImport {
                result: id.clone(),
                work: move || {
                    sender.send(id).unwrap();
                    Ok(())
                },
                registration_failed: || Ok(()),
            })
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
fn retired_case_runs_registration_cleanup_and_records_a_terminal_job() {
    let root = tempfile::tempdir().unwrap();
    let (case, _, connection) = test_support::create_case(root.path(), "retired-import");
    let tasks = source_kernel::task_runtime::TaskManager::new();
    tasks.retire_case_and_drain(&case.id.0, std::time::Duration::from_secs(1));
    let cleanup_called = Arc::new(AtomicBool::new(false));
    let registration_cleanup = Arc::clone(&cleanup_called);
    let failure_connection = &connection;
    let error = submit_prepared(
        ImportSubmission {
            connection: &connection,
            case_id: &case.id,
            tasks: &tasks,
            kind: "Import",
            detail: "Queued source",
            events: None,
        },
        move |job, _| {
            let id = job.0.clone();
            Ok(PreparedImport {
                result: id.clone(),
                work: || panic!("a retired case must not execute a source import"),
                registration_failed: move || {
                    JobRepo::new(failure_connection)
                        .fail(&domain::JobId(id), "Import task registration failed")
                        .map_err(transport::CommandError::from_typed_service_error)?;
                    registration_cleanup.store(true, Ordering::Release);
                    Ok(())
                },
            })
        },
    )
    .unwrap_err();
    assert_eq!(error.category, "internal");
    assert!(cleanup_called.load(Ordering::Acquire));
    let status: String = connection
        .query_row("SELECT status FROM jobs", [], |row| row.get(0))
        .unwrap();
    assert_eq!(status, "failed");
}
