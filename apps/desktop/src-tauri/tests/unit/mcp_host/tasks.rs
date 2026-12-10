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
            app_services::case_service::create_case(temporary.path(), "Report recovery", None)
                .unwrap();
        let case_root = active.case_root.clone();
        let connection = active.connection().unwrap();
        let admitted = app_services::mcp_host_service::task_submission::report(
            app_services::mcp_host_service::task_submission::TaskSubmission {
                connection: &connection,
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
    let reopened = app_services::case_service::open_case(&case_root).unwrap();
    app_services::job_service::recover_interrupted_jobs(&reopened.connection().unwrap()).unwrap();
    state.set_test_case(Some(reopened));
    let snapshot = crate::state::case_access::require_active_case(&state).unwrap();
    crate::mcp_host::recovery::recover_pending(&state, &snapshot).unwrap();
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
    let connection = source_kernel::connection::open_existing_case_db(&snapshot.db_path()).unwrap();
    assert_eq!(
        persistence_sqlite::repositories::job_repo::JobRepo::new(&connection)
            .list_recent(10)
            .unwrap()
            .len(),
        1
    );
    assert_eq!(
        app_services::report::get_report_history(&connection, &snapshot.case_id)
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
        app_services::case_service::create_case(temporary.path(), "Report requests", None).unwrap(),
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
    let active =
        app_services::case_service::create_case(temporary.path(), "Protocol task", None).unwrap();
    let case_root = active.case_root.clone();
    state.set_test_case(Some(active));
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
            idempotency_key: None,
        },
    )
    .unwrap();
    let started: Value = request(
        &endpoint,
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
    tokio::time::timeout(std::time::Duration::from_secs(10), async {
        loop {
            let response: Value = request(&endpoint, query.clone())
                .await
                .json()
                .await
                .unwrap();
            assert_eq!(response["result"]["taskId"], task_id, "{response}");
            match response["result"]["status"].as_str().unwrap() {
                "completed" => break,
                "failed" | "cancelled" => panic!("{response}"),
                _ => tokio::time::sleep(std::time::Duration::from_millis(50)).await,
            }
        }
    })
    .await
    .unwrap();
    state.set_test_case(Some(
        app_services::case_service::open_case(&case_root).unwrap(),
    ));
    let stale: Value = request(&endpoint, query).await.json().await.unwrap();
    assert!(stale["error"].is_object(), "{stale}");
    state.mcp_host().shutdown();
}
