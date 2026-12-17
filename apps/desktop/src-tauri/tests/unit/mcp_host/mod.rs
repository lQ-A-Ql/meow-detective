use super::*;
use crate::state::AppState;
use domain::mcp::{HostPolicy, ToolCallRequest};
use serde_json::{json, Value};

mod files;
mod image_steg;
mod tasks;

async fn server() -> (AppState, String, tempfile::TempDir) {
    let workspace =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../.codex-tmp/mcp-host");
    std::fs::create_dir_all(&workspace).unwrap();
    let temporary = tempfile::tempdir_in(workspace).unwrap();
    let state = AppState::new(temporary.path().to_owned());
    state
        .mcp_host()
        .start_on(state.clone(), "127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();
    let endpoint = format!(
        "http://{}/mcp",
        state.mcp_host().status().unwrap().listener.unwrap()
    );
    (state, endpoint, temporary)
}

async fn request(endpoint: &str, value: Value) -> reqwest::Response {
    reqwest::Client::new()
        .post(endpoint)
        .header("Accept", "application/json, text/event-stream")
        .header("MCP-Protocol-Version", "2025-03-26")
        .json(&value)
        .send()
        .await
        .unwrap()
}

async fn call(endpoint: &str, name: &str, arguments: Value) -> Value {
    let response = request(endpoint, json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":arguments}})).await;
    assert_eq!(response.status(), 200);
    response.json::<Value>().await.unwrap()["result"].clone()
}

#[tokio::test]
async fn http_handshake_discovery_resources_prompts_and_settings() {
    let (state, endpoint, temporary) = server().await;
    state.set_test_case(Some(
        app_services::cases::create_case(temporary.path(), "MCP Case", None).unwrap(),
    ));
    let response = request(&endpoint, json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-03-26","capabilities":{},"clientInfo":{"name":"regression","version":"1"}}})).await;
    assert_eq!(response.status(), 200);
    assert!(response.headers().get("MCP-Session-Id").is_none());
    let result: Value = response.json().await.unwrap();
    assert_eq!(result["result"]["serverInfo"]["name"], "Meow_Detective");
    assert_eq!(result["result"]["protocolVersion"], "2025-03-26");
    assert_eq!(
        request(
            &endpoint,
            json!({"jsonrpc":"2.0","method":"notifications/initialized"})
        )
        .await
        .status(),
        202
    );
    let result: Value = request(
        &endpoint,
        json!({"jsonrpc":"2.0","id":"tools","method":"tools/list"}),
    )
    .await
    .json()
    .await
    .unwrap();
    let tools = result["result"]["tools"].as_array().unwrap();
    let actual: Vec<_> = tools
        .iter()
        .map(|tool| tool["name"].as_str().unwrap())
        .collect();
    let catalog = mcp_adapter::tool_catalog();
    let expected: Vec<_> = catalog.iter().map(|tool| tool.name.as_str()).collect();
    assert_eq!(actual, expected);
    for name in [
        "forensics.read_file",
        "forensics.close_file",
        "forensics.analyze_image_steg",
        "forensics.open_registry_hive",
    ] {
        let tool = tools.iter().find(|tool| tool["name"] == name).unwrap();
        assert_eq!(tool["annotations"]["readOnlyHint"], true);
        assert_eq!(tool["annotations"]["destructiveHint"], false);
    }
    let resources: Value = request(
        &endpoint,
        json!({"jsonrpc":"2.0","id":2,"method":"resources/list"}),
    )
    .await
    .json()
    .await
    .unwrap();
    let uri = resources["result"]["resources"][0]["uri"].as_str().unwrap();
    let resource: Value = request(
        &endpoint,
        json!({"jsonrpc":"2.0","id":3,"method":"resources/read","params":{"uri":uri}}),
    )
    .await
    .json()
    .await
    .unwrap();
    let data: Value =
        serde_json::from_str(resource["result"]["contents"][0]["text"].as_str().unwrap()).unwrap();
    assert!(data["dataSources"].is_array());
    let templates: Value = request(
        &endpoint,
        json!({"jsonrpc":"2.0","id":4,"method":"resources/templates/list"}),
    )
    .await
    .json()
    .await
    .unwrap();
    assert_eq!(
        templates["result"]["resourceTemplates"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    let prompts: Value = request(
        &endpoint,
        json!({"jsonrpc":"2.0","id":5,"method":"prompts/list"}),
    )
    .await
    .json()
    .await
    .unwrap();
    assert_eq!(prompts["result"]["prompts"].as_array().unwrap().len(), 3);
    let prompt: Value = request(&endpoint, json!({"jsonrpc":"2.0","id":6,"method":"prompts/get","params":{"name":"case-overview","arguments":{}}})).await.json().await.unwrap();
    assert_eq!(prompt["result"]["messages"].as_array().unwrap().len(), 2);
    let invalid: Value = request(&endpoint, json!({"jsonrpc":"2.0","id":7,"method":"prompts/get","params":{"name":"linux-services-docker","arguments":{}}})).await.json().await.unwrap();
    assert!(invalid["error"].is_object());
    let result = call(&endpoint, "forensics.get_current_case", json!({})).await;
    assert_eq!(result["isError"], false);
    assert_eq!(result["structuredContent"]["name"], "MCP Case");
    let metrics = call(&endpoint, "forensics.get_mcp_metrics", json!({})).await;
    assert!(
        metrics["structuredContent"]["totalCalls"]
            .as_str()
            .unwrap()
            .parse::<u64>()
            .unwrap()
            >= 1
    );
    state
        .mcp_host()
        .configure(
            state.clone(),
            HostPolicy {
                enabled: true,
                disabled_tools: ["forensics.get_current_case".into()].into_iter().collect(),
            },
        )
        .await
        .unwrap();
    assert_eq!(
        call(&endpoint, "forensics.get_current_case", json!({})).await["isError"],
        true
    );
    let stored: Value =
        serde_json::from_slice(&std::fs::read(temporary.path().join("mcp-host.json")).unwrap())
            .unwrap();
    assert_eq!(stored["disabledTools"][0], "forensics.get_current_case");
    for (name, arguments) in [
        ("forensics.get_data_source", json!({})),
        (
            "forensics.get_data_source",
            json!({"dataSourceId":"missing-source"}),
        ),
        (
            "forensics.get_timeline_event",
            json!({"eventId":"missing-event"}),
        ),
    ] {
        let result = call(&endpoint, name, arguments).await;
        assert_eq!(result["isError"], true);
        assert!(result["structuredContent"]["error"]["code"].is_string());
    }
    state.set_test_case(Some(
        app_services::cases::create_case(temporary.path(), "Second Case", None).unwrap(),
    ));
    assert_eq!(
        call(&endpoint, "forensics.list_data_sources", json!({})).await["isError"],
        false
    );
    state.mcp_host().shutdown();
    tokio::task::yield_now().await;
    assert!(state.mcp_host().status().unwrap().listener.is_none());
    assert!(reqwest::Client::new()
        .post(endpoint)
        .json(&json!({}))
        .send()
        .await
        .is_err());
}

#[tokio::test]
async fn http_trusts_connected_clients_and_requires_an_active_case() {
    let (state, endpoint, temporary) = server().await;
    let ping = json!({"jsonrpc":"2.0","id":1,"method":"ping"});
    assert_eq!(request(&endpoint, ping.clone()).await.status(), 403);
    state.set_test_case(Some(
        app_services::cases::create_case(temporary.path(), "Trusted clients", None).unwrap(),
    ));
    for headers in [
        vec![],
        vec![
            ("Origin", "https://client.example"),
            ("Host", "client.example:3001"),
            ("Authorization", "Bearer unused"),
        ],
    ] {
        let client = reqwest::Client::new();
        let mut request = client
            .post(&endpoint)
            .header("Accept", "application/json, text/event-stream")
            .json(&ping);
        for (name, value) in headers {
            request = request.header(name, value);
        }
        let response = request.send().await.unwrap();
        assert_eq!(response.status(), 200);
        assert!(response.headers().get("www-authenticate").is_none());
        assert!(response.json::<Value>().await.unwrap()["result"].is_object());
    }
    let response = reqwest::Client::new()
        .post(&endpoint)
        .header("Accept", "application/json, text/event-stream")
        .header("Content-Type", "application/json")
        .body("x".repeat(65 * 1024))
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), 413);
    state.mcp_host().shutdown();
}

#[tokio::test]
async fn http_can_cancel_an_existing_case_job() {
    let (state, endpoint, temporary) = server().await;
    state.set_test_case(Some(
        app_services::cases::create_case(temporary.path(), "Cancel case", None).unwrap(),
    ));
    let job = {
        let active = crate::state::require_active_case(&state).unwrap();
        let connection = state.get_connection().unwrap();
        persistence_sqlite::repositories::JobRepo::new(connection.session())
            .create(&active.meta.id.0, "Content index")
            .unwrap()
    };
    let result = call(&endpoint, "forensics.cancel_job", json!({"jobId":job.0})).await;
    assert_eq!(result["isError"], false);
    assert_eq!(result["structuredContent"]["cancelRequested"], true);
    assert_eq!(result["structuredContent"]["status"], "cancelling");
    state.mcp_host().shutdown();
}

#[tokio::test]
async fn http_cancel_job_settles_a_queued_import_and_survives_reopen() {
    use domain::structure::RunState;
    use persistence_sqlite::repositories::{JobRepo, StructureLifecycleRepo, StructureRunRepo};
    use structure_runtime::intake::{submit_import_job, ImportJobRequest};

    let (state, endpoint, temporary) = server().await;
    let active =
        app_services::cases::create_case(temporary.path(), "MCP import cancel", None).unwrap();
    let root = active.case_root.clone();
    let image = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../../testdata/fixtures/public-medium/iso/medium.iso");
    let (owner, job_id) = {
        let mut connection = active.write_session().unwrap();
        let config = import_core::pipeline::prepare_import_source_config_with_kind(
            image.to_str().unwrap(),
            domain::DataSourcePlatform::Linux,
            None,
            Some(domain::DataSourceKind::Raw),
        )
        .unwrap();
        let submitted = submit_import_job(ImportJobRequest {
            connection: &mut connection,
            root: &root,
            case_id: &active.meta.id,
            request_key: "mcp-cancel-queued",
            input_sha256: &"b".repeat(64),
            sources: vec![config],
            evidence_set: None,
            analysis_mode: import_core::processing::ImportAnalysisMode::MetadataOnly,
            max_import_workers: Some(1),
            max_analysis_workers: Some(1),
        })
        .unwrap();
        assert_eq!(submitted.run.state, RunState::Queued);
        (
            submitted.run.registration.owner,
            submitted.run.registration.job_id.unwrap(),
        )
    };
    state.set_test_case(Some(active));
    let first = call(&endpoint, "forensics.cancel_job", json!({"jobId":&job_id})).await;
    assert_eq!(first["isError"], false, "{first}");
    assert_eq!(first["structuredContent"]["cancelRequested"], true);
    assert_eq!(first["structuredContent"]["status"], "cancelled");
    let repeated = call(&endpoint, "forensics.cancel_job", json!({"jobId":&job_id})).await;
    assert_eq!(repeated["isError"], false, "{repeated}");
    let replay: transport::proto::meow::mcp::v1::CancelHostJobResult =
        transport::proto_json::from_value(
            "meow.mcp.v1.CancelHostJobResult",
            repeated["structuredContent"].clone(),
        )
        .unwrap();
    assert!(!replay.cancel_requested);
    assert_eq!(replay.status, "cancelled");

    state.set_test_case(None);
    let reopened = app_services::cases::open_case(&root).unwrap();
    let conn = reopened.write_session().unwrap();
    let run = StructureRunRepo::new(&*conn)
        .get(&owner.key)
        .unwrap()
        .unwrap();
    assert_eq!(run.state, RunState::Cancelled);
    assert_eq!(run.registration.owner, owner);
    assert_eq!(
        JobRepo::new(&*conn)
            .find_by_id(&domain::JobId(job_id))
            .unwrap()
            .unwrap()
            .status,
        "cancelled"
    );
    assert!(StructureLifecycleRepo::new(&*conn)
        .get_publication(&owner)
        .unwrap()
        .is_none());
    assert_eq!(state.task_manager().task_count(), 0);
    state.mcp_host().shutdown();
}

#[tokio::test]
async fn persisted_stop_and_invalid_settings_keep_the_service_stopped() {
    let temporary = tempfile::tempdir().unwrap();
    let state = AppState::new(temporary.path().to_owned());
    let settings = HostPolicy {
        enabled: false,
        disabled_tools: ["forensics.get_current_case".into()].into_iter().collect(),
    };
    state
        .mcp_host()
        .configure(state.clone(), settings.clone())
        .await
        .unwrap();
    let reloaded = AppState::new(temporary.path().to_owned());
    reloaded.mcp_host().initialize(reloaded.clone()).await;
    assert_eq!(reloaded.mcp_host().status().unwrap().policy, settings);
    assert!(reloaded.mcp_host().status().unwrap().listener.is_none());
    for bytes in [
        b"invalid-json".to_vec(),
        br#"{"enabled":"invalid","disabledTools":[]}"#.to_vec(),
        br#"{"enabled":true,"unknown":true}"#.to_vec(),
        vec![b' '; 33 * 1024],
    ] {
        std::fs::write(state.mcp_host_settings_path(), bytes).unwrap();
        reloaded.mcp_host().initialize(reloaded.clone()).await;
        let status = reloaded.mcp_host().status().unwrap();
        assert!(!status.policy.enabled);
        assert!(status.listener.is_none());
        assert!(status.last_error.is_some());
    }
}

#[tokio::test]
async fn settings_defaults_and_listener_failures_preserve_current_configuration() {
    let (mut state, _, temporary) = server().await;
    let bound = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let other = AppState::default();
    assert!(other
        .mcp_host()
        .start_on(other.clone(), bound.local_addr().unwrap())
        .await
        .is_err());
    assert!(other.mcp_host().status().unwrap().listener.is_none());
    let blocker = temporary.path().join("not-a-directory");
    std::fs::write(&blocker, b"blocker").unwrap();
    state.set_test_mcp_settings_path(blocker.join("mcp-host.json"));
    let before = state.mcp_host().status().unwrap().policy;
    let changed = HostPolicy {
        enabled: true,
        disabled_tools: ["forensics.get_current_case".into()].into_iter().collect(),
    };
    assert!(state
        .mcp_host()
        .configure(state.clone(), changed)
        .await
        .is_err());
    assert_eq!(state.mcp_host().status().unwrap().policy, before);
    assert!(state.mcp_host().status().unwrap().listener.is_some());
    state.mcp_host().shutdown();
    state.set_test_mcp_settings_path(temporary.path().join("mcp-host.json"));
    std::fs::write(
        state.mcp_host_settings_path(),
        br#"{"enabled":false,"disabledTools":[]}"#,
    )
    .unwrap();
    state.mcp_host().initialize(state.clone()).await;
    let settings = state.mcp_host().status().unwrap().policy;
    assert!(!settings.enabled);
    assert!(settings.disabled_tools.is_empty());
}

#[tokio::test]
async fn tools_require_active_case() {
    let result = call_tool(
        AppState::default(),
        ToolCallRequest {
            name: "forensics.get_current_case".into(),
            arguments: json!({}),
        },
    )
    .await
    .unwrap_err();
    assert!(result.message.contains("case"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn concurrent_tool_calls_share_the_execution_queue() {
    let temporary = tempfile::tempdir().unwrap();
    let state = AppState::default();
    state.set_test_case(Some(
        app_services::cases::create_case(temporary.path(), "Concurrent MCP", None).unwrap(),
    ));
    let mut tasks = Vec::new();
    for _ in 0..10 {
        let state = state.clone();
        tasks.push(tokio::spawn(async move {
            call_tool(
                state,
                ToolCallRequest {
                    name: "forensics.get_current_case".into(),
                    arguments: json!({}),
                },
            )
            .await
        }));
    }
    for task in tasks {
        assert!(task.await.unwrap().is_ok());
    }
}
