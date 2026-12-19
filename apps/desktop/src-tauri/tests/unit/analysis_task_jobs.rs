use std::{path::PathBuf, sync::Arc};

use persistence_sqlite::repositories::JobRepo;
use tempfile::TempDir;
use transport::CommandError;

use super::{execute_with_outcome, AnalysisTaskOutcome};

struct Fixture {
    _temp: TempDir,
    db_path: PathBuf,
    case_id: domain::CaseId,
    job_id: domain::JobId,
}

fn fixture(name: &str) -> Fixture {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.codex-tmp/analysis-task-jobs");
    std::fs::create_dir_all(&directory).unwrap();
    let temp = tempfile::tempdir_in(directory).unwrap();
    let active = app_services::cases::create_case(temp.path(), name, None).unwrap();
    let db_path = active.db_path();
    let connection = source_kernel::source_db::open_existing_case_db(&db_path).unwrap();
    let job_id = JobRepo::new(&connection)
        .create(&active.meta.id.0, "Analysis test")
        .unwrap();
    drop(connection);
    Fixture {
        _temp: temp,
        db_path,
        case_id: active.meta.id.clone(),
        job_id,
    }
}

fn status(fixture: &Fixture) -> String {
    let connection = source_kernel::source_db::open_existing_case_db(&fixture.db_path).unwrap();
    JobRepo::new(&connection).list_recent(1).unwrap()[0]
        .status
        .clone()
}

#[test]
fn committed_operation_marks_job_completed() {
    let fixture = fixture("analysis-managed-success");
    let value = execute_with_outcome::<_, _>(
        None,
        source_kernel::source_db::open_existing_case_db(&fixture.db_path).unwrap(),
        &fixture.case_id.0,
        &fixture.job_id.0,
        "Analysis test",
        Arc::new(std::sync::atomic::AtomicBool::new(false)),
        |_, _| Ok(AnalysisTaskOutcome::with_counts(7, 0, 0)),
    )
    .unwrap();

    assert_eq!(value, 7);
    assert_eq!(status(&fixture), "completed");
}

#[test]
fn cancelled_operation_keeps_cancelled_terminal_state() {
    let fixture = fixture("analysis-managed-cancelled");
    let error = execute_with_outcome::<(), _>(
        None,
        source_kernel::source_db::open_existing_case_db(&fixture.db_path).unwrap(),
        &fixture.case_id.0,
        &fixture.job_id.0,
        "Analysis test",
        Arc::new(std::sync::atomic::AtomicBool::new(true)),
        |_, _| Err(CommandError::cancelled("cancelled by test")),
    )
    .unwrap_err();

    assert_eq!(error.category, "cancelled");
    assert_eq!(status(&fixture), "cancelled");
}

#[test]
fn failed_operation_marks_job_failed() {
    let fixture = fixture("analysis-managed-failed");
    let error = execute_with_outcome::<(), _>(
        None,
        source_kernel::source_db::open_existing_case_db(&fixture.db_path).unwrap(),
        &fixture.case_id.0,
        &fixture.job_id.0,
        "Analysis test",
        Arc::new(std::sync::atomic::AtomicBool::new(false)),
        |_, _| Err(CommandError::internal("analysis failed")),
    )
    .unwrap_err();

    assert_eq!(error.category, "internal");
    assert_eq!(status(&fixture), "failed");
}

#[test]
fn published_partial_result_keeps_its_value_and_marks_job_failed() {
    let fixture = fixture("analysis-managed-partial");
    let value = execute_with_outcome(
        None,
        source_kernel::source_db::open_existing_case_db(&fixture.db_path).unwrap(),
        &fixture.case_id.0,
        &fixture.job_id.0,
        "Analysis test",
        Arc::new(std::sync::atomic::AtomicBool::new(false)),
        |_, _| Ok(AnalysisTaskOutcome::with_counts(7, 2, 1)),
    )
    .unwrap();
    assert_eq!(value, 7);
    let connection = source_kernel::source_db::open_existing_case_db(&fixture.db_path).unwrap();
    let jobs = JobRepo::new(&connection).list_recent(1).unwrap();
    assert_eq!(jobs[0].status, "failed");
    assert_eq!(jobs[0].warning_count, 2);
    assert_eq!(jobs[0].failed_count, 1);
    assert!(jobs[0].partial);
}

#[test]
fn committed_warning_only_result_marks_job_completed_with_counts() {
    let fixture = fixture("analysis-managed-warning");
    execute_with_outcome(
        None,
        source_kernel::source_db::open_existing_case_db(&fixture.db_path).unwrap(),
        &fixture.case_id.0,
        &fixture.job_id.0,
        "Analysis test",
        Arc::new(std::sync::atomic::AtomicBool::new(false)),
        |_, _| Ok(AnalysisTaskOutcome::with_counts((), 2, 0)),
    )
    .unwrap();
    let connection = source_kernel::source_db::open_existing_case_db(&fixture.db_path).unwrap();
    let jobs = JobRepo::new(&connection).list_recent(1).unwrap();
    assert_eq!(jobs[0].status, "completed");
    assert_eq!(jobs[0].warning_count, 2);
    assert_eq!(jobs[0].failed_count, 0);
    assert!(jobs[0].partial);
}

#[test]
fn pre_admission_cancel_never_executes_the_report_operation() {
    let fixture = fixture("cancel-before-start");
    let connection = source_kernel::source_db::open_existing_case_db(&fixture.db_path).unwrap();
    JobRepo::new(&connection)
        .mark_cancelling(&fixture.job_id, "cancel")
        .unwrap();
    let error = execute_with_outcome::<(), _>(
        None,
        connection,
        &fixture.case_id.0,
        &fixture.job_id.0,
        "Analysis test",
        Arc::new(std::sync::atomic::AtomicBool::new(true)),
        |_, _| panic!("cancelled job was admitted"),
    )
    .unwrap_err();
    assert_eq!(error.category, "cancelled");
    assert_eq!(status(&fixture), "cancelled");
}
