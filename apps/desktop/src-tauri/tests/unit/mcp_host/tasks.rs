use super::{call, request, server};
use serde_json::{json, Value};
use transport::proto::meow::{jobs::v1 as jobs_wire, mcp::v1 as wire};

#[tokio::test]
async fn reopening_dispatches_the_original_pending_report_and_reuses_its_binding() {
    let (state, endpoint, temporary) = server().await;
    let input = wire::StartReportExportRequest {
        template_id: "report-summary".into(),
        format: "json".into(),
        idempotency_key: Some("pending-report".into()),
    };
    let (case_root, admitted) = {
        let active =
            app_services::cases::create_case(temporary.path(), "Report recovery", None).unwrap();
        let case_root = active.case_root.clone();
        let mut connection = active.write_session().unwrap();
        let admitted = mcp_adapter::task_submission::report(
            &app_services::cases::CaseOperations,
            mcp_adapter::task_submission::TaskSubmission {
                connection: &mut connection,
                root: &case_root,
                case_id: &active.meta.id,
                session_id: &active.session_id,
                principal_id: "http",
                idempotency_key: input.idempotency_key.as_deref(),
            },
            domain::report::ReportFormat::Json,
        )
        .unwrap();
        (case_root, admitted)
    };
    let reopened = app_services::cases::open_case(&case_root).unwrap();
    app_services::tasks::recover_interrupted_jobs(&*reopened.write_session().unwrap()).unwrap();
    state.set_test_case(Some(reopened));
    let snapshot = crate::state::require_active_case(&state).unwrap();
    crate::mcp_host::recovery::PendingDispatches::default()
        .recover(&state, &snapshot)
        .unwrap();
    for (_, result) in state
        .task_manager()
        .wait_all(std::time::Duration::from_secs(10))
    {
        result.unwrap();
    }
    let arguments =
        transport::proto_json::to_value("meow.mcp.v1.StartReportExportRequest", &input).unwrap();
    let replay = call(&endpoint, "forensics.start_report_export", arguments).await;
    assert_eq!(replay["isError"], false, "{replay}");
    let replay_job: jobs_wire::JobSnapshot = transport::proto_json::from_value(
        "meow.jobs.v1.JobSnapshot",
        replay["structuredContent"].clone(),
    )
    .unwrap();
    assert_eq!(replay_job.id, admitted.job_id.0);
    assert_eq!(replay_job.status, jobs_wire::JobStatus::Completed as i32);
    let connection = persistence_sqlite::CaseReadSession::open(&snapshot.db_path()).unwrap();
    assert_eq!(
        persistence_sqlite::repositories::JobRepo::new(&connection)
            .list_recent(10)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        app_services::investigation::get_report_history(&connection, &snapshot.case_id)
            .unwrap()
            .len(),
        1
    );
    state.mcp_host().shutdown();
}

#[tokio::test]
async fn report_requests_share_idempotency_across_connections() {
    let (state, endpoint, temporary) = server().await;
    state.set_test_case(Some(
        app_services::cases::create_case(temporary.path(), "Report requests", None).unwrap(),
    ));
    let input = wire::StartReportExportRequest {
        template_id: "report-summary".into(),
        format: "json".into(),
        idempotency_key: Some("report-1".into()),
    };
    let arguments =
        transport::proto_json::to_value("meow.mcp.v1.StartReportExportRequest", &input).unwrap();
    let first = call(
        &endpoint,
        "forensics.start_report_export",
        arguments.clone(),
    )
    .await;
    assert_eq!(first["isError"], false, "{first}");
    let job_id = first["structuredContent"]["jobId"].as_str().unwrap();
    let second = call(&endpoint, "forensics.start_report_export", arguments).await;
    assert_eq!(second["isError"], false, "{second}");
    let second_job: jobs_wire::JobSnapshot = transport::proto_json::from_value(
        "meow.jobs.v1.JobSnapshot",
        second["structuredContent"].clone(),
    )
    .unwrap();
    assert_eq!(second_job.id, job_id);
    let conflict = call(
        &endpoint,
        "forensics.start_report_export",
        transport::proto_json::to_value(
            "meow.mcp.v1.StartReportExportRequest",
            &wire::StartReportExportRequest {
                format: "html".into(),
                ..input
            },
        )
        .unwrap(),
    )
    .await;
    assert_eq!(conflict["structuredContent"]["error"]["code"], "CONFLICT");
    let job_request = transport::proto_json::to_value(
        "meow.mcp.v1.HostJobRequest",
        &wire::HostJobRequest {
            job_id: job_id.into(),
        },
    )
    .unwrap();
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let result = call(&endpoint, "forensics.get_job", job_request.clone()).await;
            assert_eq!(result["isError"], false, "{result}");
            let job: jobs_wire::JobSnapshot = transport::proto_json::from_value(
                "meow.jobs.v1.JobSnapshot",
                result["structuredContent"].clone(),
            )
            .unwrap();
            assert_eq!(job.id, job_id);
            match jobs_wire::JobStatus::try_from(job.status).unwrap() {
                jobs_wire::JobStatus::Completed => break,
                jobs_wire::JobStatus::Failed
                | jobs_wire::JobStatus::Cancelled
                | jobs_wire::JobStatus::Warning => {
                    panic!("{result}")
                }
                jobs_wire::JobStatus::Unspecified => panic!("job status is unspecified"),
                jobs_wire::JobStatus::Pending
                | jobs_wire::JobStatus::Running
                | jobs_wire::JobStatus::Cancelling => {
                    tokio::time::sleep(std::time::Duration::from_millis(50)).await
                }
            }
        }
    })
    .await
    .unwrap();
    let history = call(&endpoint, "forensics.get_report_history", json!({})).await;
    assert_eq!(history["structuredContent"].as_array().unwrap().len(), 1);
    state.mcp_host().shutdown();
}

#[tokio::test]
async fn protocol_tasks_are_shared_between_clients_and_bound_to_the_case_session() {
    let (state, endpoint, temporary) = server().await;
    let active = app_services::cases::create_case(temporary.path(), "Protocol task", None).unwrap();
    let case_root = active.case_root.clone();
    state.set_test_case(Some(active));
    let (terminal, query) = protocol_report(&endpoint, None).await;
    assert_eq!(terminal["status"], "completed", "{terminal}");
    let output = &terminal["result"]["structuredContent"];
    assert_eq!(output["status"], "completed");
    assert!(output["jobId"].is_string());
    assert_eq!(output["jobId"], output["task"]["id"]);
    state.set_test_case(Some(app_services::cases::open_case(&case_root).unwrap()));
    let stale: Value = request(&endpoint, query).await.json().await.unwrap();
    assert!(stale["error"].is_object(), "{stale}");
    state.mcp_host().shutdown();
}

#[tokio::test]
async fn protocol_reports_failed_and_cancelled_jobs_with_their_persisted_outcomes() {
    use persistence_sqlite::repositories::JobRepo;
    let (state, endpoint, temporary) = server().await;
    let active =
        app_services::cases::create_case(temporary.path(), "Protocol outcomes", None).unwrap();
    let mut jobs = Vec::new();
    {
        let mut db = active.write_session().unwrap();
        for key in ["failed", "cancelled"] {
            let admitted = mcp_adapter::task_submission::report(
                &app_services::cases::CaseOperations,
                mcp_adapter::task_submission::TaskSubmission {
                    connection: &mut db,
                    root: &active.case_root,
                    case_id: &active.meta.id,
                    session_id: &active.session_id,
                    principal_id: "http",
                    idempotency_key: Some(key),
                },
                domain::report::ReportFormat::Json,
            )
            .unwrap();
            let repo = JobRepo::new(&*db);
            if key == "failed" {
                assert!(repo
                    .fail_pending(
                        &active.meta.id.0,
                        &admitted.job_id,
                        r"SELECT private_data FROM C:\secret.db"
                    )
                    .unwrap());
            } else {
                assert!(repo
                    .cancel_pending_report(&admitted.job_id, "cancelled")
                    .unwrap());
            }
            jobs.push((key, admitted.job_id));
        }
    }
    state.set_test_case(Some(active));
    let snapshot = crate::state::require_active_case(&state).unwrap();
    for (key, job) in jobs {
        let (terminal, _) = protocol_report(&endpoint, Some(key)).await;
        assert_eq!(terminal["status"], key, "{terminal}");
        assert!(terminal.get("result").is_none());
        if key == "failed" {
            assert_eq!(
                terminal["error"]["data"],
                json!({
                    "code":"MCP_BACKGROUND_TASK_FAILED", "jobId":job.0,"status":"failed"
                })
            );
            assert!(!terminal.to_string().contains("private_data"));
            assert!(!terminal.to_string().contains("secret.db"));
        } else {
            assert!(terminal.get("error").is_none());
        }
        let db = persistence_sqlite::CaseReadSession::open(&snapshot.db_path()).unwrap();
        let repo = JobRepo::new(&db);
        assert_eq!(repo.find_by_id(&job).unwrap().unwrap().status, key);
        assert_eq!(repo.list_recent(10).unwrap().len(), 2);
    }
    state.mcp_host().shutdown();
}

async fn protocol_report(endpoint: &str, key: Option<&str>) -> (Value, Value) {
    let metadata = json!({
        "io.modelcontextprotocol/clientCapabilities":{
            "extensions":{"io.modelcontextprotocol/tasks":{}}
        }
    });
    let arguments = transport::proto_json::to_value(
        "meow.mcp.v1.StartReportExportRequest",
        &wire::StartReportExportRequest {
            template_id: "report-summary".into(),
            format: "json".into(),
            idempotency_key: key.map(str::to_owned),
        },
    )
    .unwrap();
    let started: Value = request(
        endpoint,
        json!({
            "jsonrpc":"2.0","id":1,"method":"tools/call","params":{
                "name":"forensics.start_report_export",
                "arguments":arguments,
                "_meta":metadata.clone()
            }
        }),
    )
    .await
    .json()
    .await
    .unwrap();
    assert_eq!(started["result"]["resultType"], "task", "{started}");
    let task_id = started["result"]["taskId"].as_str().unwrap();
    let query = json!({"jsonrpc":"2.0","id":2,"method":"tasks/get","params":{"taskId":task_id,"_meta":metadata}});
    let terminal = tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let response: Value = request(endpoint, query.clone()).await.json().await.unwrap();
            assert_eq!(response["result"]["taskId"], task_id, "{response}");
            match response["result"]["status"].as_str().unwrap() {
                "completed" | "failed" | "cancelled" => break response["result"].clone(),
                _ => tokio::time::sleep(std::time::Duration::from_millis(50)).await,
            }
        }
    })
    .await
    .unwrap();
    (terminal, query)
}

#[tokio::test]
async fn invalid_pending_report_does_not_stop_the_next_dispatch() {
    use persistence_sqlite::repositories::{JobRepo, McpTaskBindingRepo};
    let (state, _endpoint, temporary) = server().await;
    let active =
        app_services::cases::create_case(temporary.path(), "Mixed dispatch", None).unwrap();
    let (bad, good) = {
        let db = active.write_session().unwrap();
        let jobs = JobRepo::new(&*db);
        let mut ids = [
            jobs.create(&active.meta.id.0, "Report export").unwrap(),
            jobs.create(&active.meta.id.0, "Report export").unwrap(),
        ];
        ids.sort_by(|a, b| a.0.cmp(&b.0));
        let [bad, good] = ids;
        let dispatch = McpTaskBindingRepo::new(&*db);
        dispatch.prepare_dispatch(&bad.0, "{}").unwrap();
        let request = domain::report::ExportReportRequest {
            case_id: active.meta.id.0.clone(),
            format: domain::report::ReportFormat::Json,
            scope: Default::default(),
            data_source_id: None,
            analysis_receipts: Vec::new(),
        };
        dispatch
            .prepare_dispatch(&good.0, &serde_json::to_string(&request).unwrap())
            .unwrap();
        (bad, good)
    };
    state.set_test_case(Some(active));
    let snapshot = crate::state::require_active_case(&state).unwrap();
    crate::mcp_host::recovery::PendingDispatches::default()
        .recover(&state, &snapshot)
        .unwrap();
    for (_, result) in state
        .task_manager()
        .wait_all(std::time::Duration::from_secs(10))
    {
        result.unwrap();
    }
    let db = persistence_sqlite::CaseReadSession::open(&snapshot.db_path()).unwrap();
    let jobs = JobRepo::new(&db);
    assert_eq!(jobs.find_by_id(&bad).unwrap().unwrap().status, "failed");
    assert_eq!(jobs.find_by_id(&good).unwrap().unwrap().status, "completed");
    assert!(McpTaskBindingRepo::new(&db)
        .pending_dispatches(&snapshot.case_id)
        .unwrap()
        .is_empty());
    state.mcp_host().shutdown();
}
