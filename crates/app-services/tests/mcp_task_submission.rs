use app_services::{
    case_service, job_service,
    mcp_host_service::task_submission::{self, TaskSubmission},
};
use persistence_sqlite::repositories::{
    job_repo::JobRepo, mcp_task_binding_repo::McpTaskBindingRepo,
};
use std::process::Command;
use transport::dto::mcp_host::McpHostStartReportExportRequestDto;

#[path = "support/evidence_case.rs"]
mod fixture;

fn input() -> McpHostStartReportExportRequestDto {
    McpHostStartReportExportRequestDto {
        template_id: "report-summary".into(),
        format: "json".into(),
        idempotency_key: Some("report-1".into()),
    }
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
        let connection = active.connection().unwrap();
        assert_eq!(
            JobRepo::new(&connection).list_recent(10).unwrap().len(),
            usize::from(phase == "after_commit")
        );
        job_service::recover_interrupted_jobs(&connection).unwrap();
        let reserve = || {
            task_submission::report(
                TaskSubmission {
                    connection: &connection,
                    root: &active.case_root,
                    case_id: &active.meta.id,
                    session_id: &active.session_id,
                    principal_id: "http",
                    idempotency_key: Some("report-1"),
                },
                &input(),
            )
            .unwrap()
        };
        let first = reserve();
        let replay = reserve();
        assert_eq!(first.job_id, replay.job_id);
        assert_eq!(JobRepo::new(&connection).list_recent(10).unwrap().len(), 1);
        assert_eq!(
            McpTaskBindingRepo::new(&connection)
                .pending_dispatches(&active.meta.id.0)
                .unwrap()
                .len(),
            1
        );
        assert!(McpTaskBindingRepo::new(&connection)
            .start_job(&first.job_id)
            .unwrap());
        let report = app_services::report::export_report_for_case(
            app_services::report::ReportExportContext {
                connection: &connection,
                case: &active.meta,
                case_root: &active.case_root,
                request: &first.request,
                cancel: &std::sync::atomic::AtomicBool::new(false),
            },
        )
        .unwrap();
        JobRepo::new(&connection)
            .complete_committed(&first.job_id, &report.file_name)
            .unwrap();
        assert!(!reserve().launch);
        assert_eq!(
            app_services::report::get_report_history(&connection, &active.meta.id.0)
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
    let connection = active.connection().unwrap();
    let reserve = |request: &McpHostStartReportExportRequestDto| {
        task_submission::report(
            TaskSubmission {
                connection: &connection,
                root: &active.case_root,
                case_id: &active.meta.id,
                session_id: &active.session_id,
                principal_id: "http",
                idempotency_key: Some("report-1"),
            },
            request,
        )
    };
    reserve(&input()).unwrap();
    let mut changed = input();
    changed.format = "html".into();
    assert!(reserve(&changed).is_err());
    assert_eq!(JobRepo::new(&connection).list_recent(10).unwrap().len(), 1);
}

#[test]
fn content_binding_and_task_commit_together_and_reuse_the_original_dispatch() {
    let case = fixture::EvidenceCase::new();
    let directory = case.temp.path().join("evidence");
    std::fs::create_dir(&directory).unwrap();
    std::fs::write(directory.join("file.txt"), b"verified content").unwrap();
    let connection = case.active.connection().unwrap();
    let source = case.source(
        &connection,
        "source",
        &directory,
        domain::DataSourceKind::LogicalDirectory,
    );
    fixture::entry(&source, "source", "file", "file.txt", 16);
    let submit = || {
        task_submission::content(
            TaskSubmission {
                connection: &connection,
                root: &case.active.case_root,
                case_id: &case.active.meta.id,
                session_id: &case.active.session_id,
                principal_id: "http",
                idempotency_key: Some("content-1"),
            },
            "source",
        )
    };
    connection
        .execute_batch(
            "CREATE TEMP TRIGGER reject_content_binding BEFORE INSERT ON mcp_task_bindings
        BEGIN SELECT RAISE(ABORT,'binding unavailable'); END;",
        )
        .unwrap();
    assert!(submit().is_err());
    assert!(JobRepo::new(&connection)
        .list_recent(10)
        .unwrap()
        .is_empty());
    let count: u64 = connection
        .query_row("SELECT COUNT(*) FROM evidence_tasks", [], |row| row.get(0))
        .unwrap();
    assert_eq!(count, 0);
    connection
        .execute_batch("DROP TRIGGER reject_content_binding")
        .unwrap();
    let original = submit().unwrap();
    job_service::recover_interrupted_jobs(&connection).unwrap();
    let replay = submit().unwrap();
    assert_eq!(original.task.task_id, replay.task.task_id);
    assert!(replay.launch);
    assert_eq!(JobRepo::new(&connection).list_recent(10).unwrap().len(), 1);
    let id = domain::JobId(original.task.task_id.clone());
    assert!(McpTaskBindingRepo::new(&connection).start_job(&id).unwrap());
    let summary = app_services::content_index_service::build(
        &connection,
        &case.active.case_root,
        &case.active.meta.id,
        "source",
        &std::sync::atomic::AtomicBool::new(false),
        &|_, _| {},
    )
    .unwrap();
    assert_eq!(summary.indexed, 1);
    app_services::evidence_tasks::finish(
        &connection,
        &case.active.meta.id,
        &id.0,
        Ok(transport::dto::EvidenceTaskResultDto::ContentIndex(summary)),
    )
    .unwrap();
    let completed = submit().unwrap();
    assert_eq!(completed.task.task_id, id.0);
    assert_eq!(completed.task.state, "completed");
    assert!(!completed.launch);
}

#[test]
fn cancelled_pending_content_is_terminal_after_restart_and_cannot_be_dispatched() {
    let case = fixture::EvidenceCase::new();
    let directory = case.temp.path().join("evidence");
    std::fs::create_dir(&directory).unwrap();
    let connection = case.active.connection().unwrap();
    let source = case.source(
        &connection,
        "source",
        &directory,
        domain::DataSourceKind::LogicalDirectory,
    );
    drop(source);
    let submit = || {
        task_submission::content(
            TaskSubmission {
                connection: &connection,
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
    let admitted = submit();
    let id = domain::JobId(admitted.task.task_id.clone());
    assert!(
        job_service::request_cancellation(&connection, &id, "Cancelled by investigator").unwrap()
    );
    job_service::recover_interrupted_jobs(&connection).unwrap();
    let replay = submit();
    assert_eq!(replay.task.task_id, id.0);
    assert!(!replay.launch);
    assert_eq!(replay.task.state, "failed");
    assert!(McpTaskBindingRepo::new(&connection)
        .pending_dispatches(&case.active.meta.id.0)
        .unwrap()
        .is_empty());
    assert_eq!(
        persistence_sqlite::repositories::evidence_task_repo::EvidenceTaskRepo::new(&connection)
            .active_count(&case.active.meta.id.0)
            .unwrap(),
        0
    );
    assert_eq!(JobRepo::new(&connection).list_recent(10).unwrap().len(), 1);
}

#[test]
#[ignore = "process exit worker"]
fn mcp_submission_process_worker() {
    let root = std::path::PathBuf::from(std::env::var_os("FORENSICS_MCP_SUBMISSION_ROOT").unwrap());
    let active = case_service::open_case(&root).unwrap();
    let connection = active.connection().unwrap();
    if std::env::var("FORENSICS_MCP_SUBMISSION_PHASE").unwrap() == "before_binding" {
        connection
            .create_scalar_function(
                "end_submission_process",
                0,
                rusqlite::functions::FunctionFlags::SQLITE_UTF8,
                |_| -> rusqlite::Result<i64> { std::process::exit(73) },
            )
            .unwrap();
        connection
            .execute_batch(
                "CREATE TEMP TRIGGER stop_binding BEFORE INSERT ON mcp_task_bindings
            BEGIN SELECT end_submission_process(); END;",
            )
            .unwrap();
    }
    task_submission::report(
        TaskSubmission {
            connection: &connection,
            root: &root,
            case_id: &active.meta.id,
            session_id: &active.session_id,
            principal_id: "http",
            idempotency_key: Some("report-1"),
        },
        &input(),
    )
    .unwrap();
    std::process::exit(73);
}
