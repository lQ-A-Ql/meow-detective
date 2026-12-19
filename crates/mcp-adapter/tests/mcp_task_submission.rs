use app_services::cases as case_service;
use app_services::tasks as job_service;
use domain::report::ReportFormat;
use mcp_adapter::task_submission::{self, TaskSubmission};
use persistence_sqlite::repositories::EvidenceTaskRepo;
use persistence_sqlite::repositories::JobRepo;
use persistence_sqlite::repositories::McpTaskBindingRepo;
use std::process::Command;

#[path = "support/evidence_case.rs"]
mod fixture;

fn input() -> ReportFormat {
    ReportFormat::Json
}

#[test]
fn process_exit_before_binding_rolls_back_job_and_after_commit_reuses_it() {
    for phase in ["before_binding", "after_commit"] {
        let root = tempfile::tempdir().unwrap();
        let active = case_service::create_case(root.path(), "MCP recovery", None).unwrap();
        let status = Command::new(std::env::current_exe().unwrap())
            .args([
                "--exact",
                "mcp_submission_process_worker",
                "--ignored",
                "--nocapture",
            ])
            .env("FORENSICS_MCP_SUBMISSION_ROOT", &active.case_root)
            .env("FORENSICS_MCP_SUBMISSION_PHASE", phase)
            .status()
            .unwrap();
        assert_eq!(status.code(), Some(73));
        let mut connection = active.write_session().unwrap();
        assert_eq!(
            JobRepo::new(&*connection).list_recent(10).unwrap().len(),
            usize::from(phase == "after_commit")
        );
        job_service::recover_interrupted_jobs(&*connection).unwrap();
        let reserve = |connection: &mut persistence_sqlite::CaseWriteSession| {
            task_submission::report(
                &app_services::cases::CaseOperations,
                TaskSubmission {
                    connection,
                    root: &active.case_root,
                    case_id: &active.meta.id,
                    session_id: &active.session_id,
                    principal_id: "http",
                    idempotency_key: Some("report-1"),
                },
                input(),
            )
            .unwrap()
        };
        let first = reserve(&mut connection);
        let replay = reserve(&mut connection);
        assert_eq!(first.job_id, replay.job_id);
        assert_eq!(JobRepo::new(&*connection).list_recent(10).unwrap().len(), 1);
        assert_eq!(
            McpTaskBindingRepo::new(&*connection)
                .pending_dispatches(&active.meta.id.0)
                .unwrap()
                .len(),
            1
        );
        assert!(McpTaskBindingRepo::new(&*connection)
            .start_job(&first.job_id)
            .unwrap());
        let report = app_services::investigation::export_report_for_case(
            app_services::investigation::ReportExportContext {
                connection: &mut connection,
                case: &active.meta,
                case_root: &active.case_root,
                request: &first.request,
                cancel: &std::sync::atomic::AtomicBool::new(false),
            },
        )
        .unwrap();
        JobRepo::new(&*connection)
            .complete_committed(&first.job_id, &report.file_name)
            .unwrap();
        assert!(!reserve(&mut connection).launch);
        assert_eq!(
            app_services::investigation::get_report_history(&*connection, &active.meta.id.0)
                .unwrap()
                .len(),
            1
        );
    }
}

#[test]
fn conflicting_report_parameters_do_not_allocate_another_job() {
    let root = tempfile::tempdir().unwrap();
    let active = case_service::create_case(root.path(), "MCP request conflict", None).unwrap();
    let mut connection = active.write_session().unwrap();
    let reserve = |connection: &mut persistence_sqlite::CaseWriteSession, format: ReportFormat| {
        task_submission::report(
            &app_services::cases::CaseOperations,
            TaskSubmission {
                connection,
                root: &active.case_root,
                case_id: &active.meta.id,
                session_id: &active.session_id,
                principal_id: "http",
                idempotency_key: Some("report-1"),
            },
            format,
        )
    };
    reserve(&mut connection, input()).unwrap();
    assert!(reserve(&mut connection, ReportFormat::Html).is_err());
    assert_eq!(JobRepo::new(&*connection).list_recent(10).unwrap().len(), 1);
}

#[test]
fn content_binding_and_task_commit_together_and_reuse_the_original_dispatch() {
    let case = fixture::EvidenceCase::new();
    let directory = case.temp.path().join("evidence");
    std::fs::create_dir(&directory).unwrap();
    std::fs::write(directory.join("file.txt"), b"verified content").unwrap();
    let mut connection = case.active.write_session().unwrap();
    let source = case.building_source(
        &connection,
        "source",
        &directory,
        domain::DataSourceKind::LogicalDirectory,
    );
    fixture::entry(&source, "source", "file", "file.txt", 16);
    let submit = |connection: &mut persistence_sqlite::CaseWriteSession| {
        task_submission::content(
            &app_services::cases::CaseOperations,
            TaskSubmission {
                connection,
                root: &case.active.case_root,
                case_id: &case.active.meta.id,
                session_id: &case.active.session_id,
                principal_id: "http",
                idempotency_key: Some("content-1"),
            },
            "source",
        )
    };
    persistence_sqlite::test_fixtures::set_mcp_binding_insert_failure(&connection, true).unwrap();
    assert!(submit(&mut connection).is_err());
    assert!(JobRepo::new(&*connection)
        .list_recent(10)
        .unwrap()
        .is_empty());
    assert_eq!(EvidenceTaskRepo::new(&*connection).count_all().unwrap(), 0);
    persistence_sqlite::test_fixtures::set_mcp_binding_insert_failure(&connection, false).unwrap();
    let original = submit(&mut connection).unwrap();
    job_service::recover_interrupted_jobs(&*connection).unwrap();
    let replay = submit(&mut connection).unwrap();
    assert_eq!(original.task.task_id, replay.task.task_id);
    assert!(replay.launch);
    assert_eq!(JobRepo::new(&*connection).list_recent(10).unwrap().len(), 1);
    let id = domain::JobId(original.task.task_id.clone());
    assert!(McpTaskBindingRepo::new(&*connection)
        .start_job(&id)
        .unwrap());
    let summary = app_services::search::build(
        &mut connection,
        &case.active.case_root,
        &case.active.meta.id,
        &replay.input,
        &std::sync::atomic::AtomicBool::new(false),
        &|_, _| {},
    )
    .unwrap();
    assert_eq!(summary.indexed, 1);
    app_services::tasks::finish(
        &mut connection,
        &case.active.meta.id,
        &id.0,
        &replay.input,
        &Ok(domain::evidence_task::EvidenceTaskResult::ContentIndex(
            summary,
        )),
    )
    .unwrap();
    let completed = submit(&mut connection).unwrap();
    assert_eq!(completed.task.task_id, id.0);
    assert_eq!(
        completed.task.state,
        domain::evidence_task::EvidenceTaskState::Completed
    );
    assert!(!completed.launch);
}

#[test]
fn cancelled_pending_content_is_terminal_after_restart_and_cannot_be_dispatched() {
    let case = fixture::EvidenceCase::new();
    let directory = case.temp.path().join("evidence");
    std::fs::create_dir(&directory).unwrap();
    let mut connection = case.active.write_session().unwrap();
    let source = case.source(
        &connection,
        "source",
        &directory,
        domain::DataSourceKind::LogicalDirectory,
    );
    drop(source);
    let submit = |connection: &mut persistence_sqlite::CaseWriteSession| {
        task_submission::content(
            &app_services::cases::CaseOperations,
            TaskSubmission {
                connection,
                root: &case.active.case_root,
                case_id: &case.active.meta.id,
                session_id: &case.active.session_id,
                principal_id: "http",
                idempotency_key: Some("cancelled-content"),
            },
            "source",
        )
        .unwrap()
    };
    let admitted = submit(&mut connection);
    let id = domain::JobId(admitted.task.task_id.clone());
    assert!(
        job_service::request_cancellation(&*connection, &id, "Cancelled by investigator").unwrap()
    );
    job_service::recover_interrupted_jobs(&*connection).unwrap();
    let replay = submit(&mut connection);
    assert_eq!(replay.task.task_id, id.0);
    assert!(!replay.launch);
    assert_eq!(
        replay.task.state,
        domain::evidence_task::EvidenceTaskState::Failed
    );
    assert!(McpTaskBindingRepo::new(&*connection)
        .pending_dispatches(&case.active.meta.id.0)
        .unwrap()
        .is_empty());
    assert_eq!(
        EvidenceTaskRepo::new(&*connection)
            .active_count(&case.active.meta.id.0)
            .unwrap(),
        0
    );
    assert_eq!(JobRepo::new(&*connection).list_recent(10).unwrap().len(), 1);
}

#[test]
#[ignore = "process exit worker"]
fn mcp_submission_process_worker() {
    let root = std::path::PathBuf::from(std::env::var_os("FORENSICS_MCP_SUBMISSION_ROOT").unwrap());
    let active = case_service::open_case(&root).unwrap();
    let mut connection = active.write_session().unwrap();
    if std::env::var("FORENSICS_MCP_SUBMISSION_PHASE").unwrap() == "before_binding" {
        persistence_sqlite::test_fixtures::exit_before_mcp_binding(&connection, 73).unwrap();
    }
    task_submission::report(
        &app_services::cases::CaseOperations,
        TaskSubmission {
            connection: &mut connection,
            root: &root,
            case_id: &active.meta.id,
            session_id: &active.session_id,
            principal_id: "http",
            idempotency_key: Some("report-1"),
        },
        input(),
    )
    .unwrap();
    std::process::exit(73);
}
