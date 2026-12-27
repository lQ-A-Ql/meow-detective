use super::*;
use crate::state::AppState;
use persistence_sqlite::repositories::{EvidenceTaskRecord, EvidenceTaskRepo, JobRepo};

#[tokio::test(flavor = "current_thread")]
async fn cancellation_database_wait_keeps_the_async_runtime_responsive() {
    let directory = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../.codex-tmp/backend-mcp-monitor-validation");
    std::fs::create_dir_all(&directory).unwrap();
    let temporary = tempfile::tempdir_in(directory).unwrap();
    let state = AppState::new(temporary.path().to_owned());
    let active = app_services::cases::create_case(temporary.path(), "Monitor wait", None).unwrap();
    let case = CaseContext {
        case_id: active.meta.id.0.clone(),
        session_id: active.session_id.clone(),
    };
    let admitted = {
        let mut connection = active.write_session().unwrap();
        mcp_adapter::task_submission::report(
            &app_services::cases::CaseOperations,
            mcp_adapter::task_submission::TaskSubmission::new(
                &mut connection,
                &active.case_root,
                &active.meta.id,
                &active.session_id,
                "http",
                None,
            )
            .unwrap(),
            domain::report::ReportFormat::Json,
        )
        .unwrap()
    };
    let database = active.db_path();
    state.set_test_case(Some(active));
    let (ready, entered) = std::sync::mpsc::sync_channel(0);
    let writer = std::thread::spawn(move || {
        let mut connection =
            app_services::cases::CaseWriteSession::open_existing(&database).unwrap();
        connection
            .with_immediate_tx(|_| -> persistence_sqlite::DbResult<()> {
                ready.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(400));
                Ok(())
            })
            .unwrap();
    });
    entered.recv_timeout(Duration::from_secs(5)).unwrap();
    let started = std::time::Instant::now();
    let cases = state.case_session_reader();
    let observation = tokio::spawn(monitor(
        state,
        case,
        BackgroundTask::Report(admitted.job_id),
        true,
    ));
    tokio::time::sleep(Duration::from_millis(30)).await;
    assert!(cases.current().unwrap().is_some());
    let heartbeat = started.elapsed();
    let terminal = tokio::time::timeout(Duration::from_secs(5), observation)
        .await
        .unwrap()
        .unwrap();
    writer.join().unwrap();
    assert_eq!(terminal["status"], "cancelled");
    assert!(
        heartbeat < Duration::from_millis(200),
        "runtime heartbeat was delayed by {heartbeat:?}"
    );
}

#[tokio::test]
async fn cancellation_after_admission_uses_the_bound_job_even_when_submission_returns_an_error() {
    let temporary = tempfile::tempdir().unwrap();
    let state = AppState::new(temporary.path().to_owned());
    let active = app_services::cases::create_case(temporary.path(), "Bound report", None).unwrap();
    let case = CaseContext {
        case_id: active.meta.id.0.clone(),
        session_id: active.session_id.clone(),
    };
    let admitted = {
        let mut connection = active.write_session().unwrap();
        mcp_adapter::task_submission::report(
            &app_services::cases::CaseOperations,
            mcp_adapter::task_submission::TaskSubmission::new(
                &mut connection,
                &active.case_root,
                &active.meta.id,
                &active.session_id,
                "http",
                None,
            )
            .unwrap(),
            domain::report::ReportFormat::Json,
        )
        .unwrap()
    };
    state.set_test_case(Some(active));
    let task = BackgroundTask::Report(admitted.job_id.clone());
    let stale = CaseContext {
        session_id: "previous".into(),
        ..case.clone()
    };
    let stale_result = monitor(
        state.clone(),
        stale,
        BackgroundTask::Report(admitted.job_id.clone()),
        true,
    )
    .await;
    assert_eq!(
        stale_result["error"]["data"]["code"],
        "MCP_TASK_OBSERVATION_FAILED"
    );
    assert!(matches!(
        read_background_task(&HostContext::from(&state), &case, &task),
        Ok(Observation::Pending)
    ));
    let pending = monitor(
        state.clone(),
        case.clone(),
        BackgroundTask::Report(admitted.job_id.clone()),
        false,
    )
    .await;
    assert_eq!(pending["status"], "failed");
    assert_eq!(
        pending["error"]["data"],
        json!({"code":"MCP_TASK_OBSERVATION_FAILED","jobId":admitted.job_id.0})
    );
    let cancelled = monitor(
        state.clone(),
        case.clone(),
        BackgroundTask::Report(admitted.job_id.clone()),
        true,
    )
    .await;
    assert_eq!(cancelled["status"], "cancelled");
    assert!(matches!(
        read_background_task(&HostContext::from(&state), &case, &task),
        Err(TaskExit::Cancelled)
    ));
    let missing = BackgroundTask::Report(domain::JobId("missing".into()));
    assert!(matches!(
        cancel_background_task(&HostContext::from(&state), &case, &missing),
        Err(TaskExit::Error(_))
    ));
    let unavailable = monitor(state, case, missing, false).await;
    assert_eq!(
        unavailable["error"]["data"],
        json!({"code":"MCP_TASK_OBSERVATION_FAILED","jobId":"missing"})
    );
}

// No successful submission payload. Hold the monitor until the SDK has recorded cancellation.
async fn monitor(state: AppState, case: CaseContext, task: BackgroundTask, cancel: bool) -> Value {
    use rmcp::task_manager::{TaskManager, TaskOptions};
    let state = HostContext::from(state);
    let manager = TaskManager::new();
    let (start, gate) = tokio::sync::oneshot::channel();
    let protocol = manager.spawn(TaskOptions::default(), move |context| {
        Box::pin(async move {
            gate.await.unwrap();
            let value = wait_for_background_task(&state, &case, None, &task, &context).await?;
            Ok(CallToolResult::structured(value))
        })
    });
    if cancel {
        manager.cancel_task(&protocol.task_id).unwrap();
    }
    start.send(()).unwrap();
    tokio::time::timeout(Duration::from_secs(5), async {
        loop {
            let value = serde_json::to_value(manager.get_task(&protocol.task_id).unwrap()).unwrap();
            if value["status"] != "working" {
                return value;
            }
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap()
}

#[tokio::test]
async fn late_cancel_preserves_persisted_index_outcomes_after_submission_errors() {
    use domain::structure::{AcquisitionId, SourceBinding, SourceCaptureRef, SourceRevisionRef};
    let temporary = tempfile::tempdir().unwrap();
    let state = AppState::new(temporary.path().to_owned());
    let active = app_services::cases::create_case(temporary.path(), "Bound index", None).unwrap();
    let case = CaseContext {
        case_id: active.meta.id.0.clone(),
        session_id: active.session_id.clone(),
    };
    let source = SourceRevisionRef {
        case_id: case.case_id.clone(),
        source_id: "source-1".into(),
        revision: 1,
    };
    let input = domain::evidence_task::TaskInputIdentity::Source {
        binding: SourceBinding::new(
            SourceCaptureRef::new(source.clone(), AcquisitionId("capture".into())).unwrap(),
            "ab".repeat(32),
            "physical",
            vec![source],
        )
        .unwrap(),
        input_fingerprint: "cd".repeat(32),
    };
    let mut outcomes = Vec::new();
    {
        let db = active.write_session().unwrap();
        let jobs = JobRepo::new(&*db);
        let tasks = EvidenceTaskRepo::new(&*db);
        for status in ["failed", "cancelled", "completed"] {
            let id = jobs.create(&case.case_id, "Content index").unwrap();
            tasks
                .insert(&EvidenceTaskRecord {
                    task_id: id.0.clone(),
                    case_id: case.case_id.clone(),
                    kind: "contentIndex".into(),
                    state: "queued".into(),
                    request_json: "{}".into(),
                    fingerprint: id.0.clone(),
                    input_json: serde_json::to_string(&input).unwrap(),
                    bytes_processed: 0,
                    total_bytes: 0,
                    result_json: None,
                    error_code: None,
                })
                .unwrap();
            tasks
                .finish(
                    &case.case_id,
                    &id.0,
                    status,
                    None,
                    (status == "failed").then_some("private_detail"),
                )
                .unwrap();
            match status {
                "failed" => jobs.fail(&id, "private_detail").unwrap(),
                "cancelled" => assert!(jobs.cancel(&id, "cancelled").unwrap()),
                _ => jobs.complete_committed(&id, "complete").unwrap(),
            }
            outcomes.push((id, status));
        }
    }
    state.set_test_case(Some(active));
    let snapshot = crate::state::require_active_case(&state).unwrap();
    for (job, status) in outcomes {
        let terminal = monitor(
            state.clone(),
            case.clone(),
            BackgroundTask::Evidence(job.0.clone()),
            true,
        )
        .await;
        assert_eq!(terminal["status"], status, "{terminal}");
        if status == "failed" {
            assert_eq!(
                terminal["error"]["data"],
                json!({"taskId":job.0,"code":"MCP_BACKGROUND_TASK_FAILED","status":"failed"})
            );
            assert!(!terminal.to_string().contains("private_detail"));
        } else if status == "completed" {
            let content = &terminal["result"]["structuredContent"];
            assert_eq!(content["taskId"], job.0);
            assert_eq!(content["task"]["taskId"], job.0);
        }
        let db = persistence_sqlite::CaseReadSession::open(&snapshot.db_path()).unwrap();
        assert_eq!(
            JobRepo::new(&db).find_by_id(&job).unwrap().unwrap().status,
            status
        );
        assert_eq!(
            EvidenceTaskRepo::new(&db)
                .find(&case.case_id, &job.0)
                .unwrap()
                .unwrap()
                .state,
            status
        );
    }
}
