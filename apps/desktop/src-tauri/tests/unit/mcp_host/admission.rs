use crate::{
    mcp_host::{context::CaseContext, execution::call_tool_as, invocation::Invocation},
    state::AppState,
};
use domain::mcp::ToolCallRequest;
use mcp_adapter::McpAdmission as Admission;
use serde_json::json;
use std::sync::Arc;
use tokio::sync::Semaphore;
use tokio_util::sync::CancellationToken;

async fn wait_pending(admission: &Admission, expected: u32) {
    tokio::time::timeout(std::time::Duration::from_secs(3), async {
        while admission.pending_total() != expected {
            tokio::task::yield_now().await;
        }
    })
    .await
    .unwrap();
}

// Queue deadlines use virtual time so real SQLite audit writes cannot consume
// the one-second audit admission window while the machine is under load.
#[tokio::test(start_paused = true)]
async fn rejected_requests_return_typed_errors_and_audit_safe_metadata() {
    let temporary = tempfile::tempdir().unwrap();
    let state = AppState::new(temporary.path().to_owned());
    let active = app_services::cases::create_case(temporary.path(), "Request audit", None).unwrap();
    let case = CaseContext {
        case_id: active.meta.id.0.clone(),
        session_id: active.session_id.clone(),
    };
    state.set_test_case(Some(active));
    let occupied = state
        .mcp_host()
        .requests
        .clone()
        .acquire_many_owned(2)
        .await
        .unwrap();
    let request = ToolCallRequest {
        name: "forensics.get_current_case".into(),
        arguments: json!({}),
    };
    let mut waiting = Vec::new();
    for _ in 0..16 {
        let (state, request, case) = (state.clone(), request.clone(), case.clone());
        waiting.push(tokio::spawn(async move {
            call_tool_as(state, request, Some(case), CancellationToken::new())
                .await
                .unwrap_err()
        }));
    }
    wait_pending(&state.mcp_host().admission, 16).await;
    let full = call_tool_as(
        state.clone(),
        request.clone(),
        Some(case.clone()),
        CancellationToken::new(),
    )
    .await
    .unwrap_err();
    let error = full;
    assert_eq!(error.code, "MCP_QUEUE_FULL");
    assert_eq!(error.recoverable, Some(true));
    for waiter in waiting {
        let error = waiter.await.unwrap();
        assert_eq!(error.code, "MCP_QUEUE_TIMEOUT");
        assert_eq!(error.category, "timeout");
    }
    let unknown = call_tool_as(
        state.clone(),
        ToolCallRequest {
            name: "private-input-must-not-enter-audit".into(),
            arguments: json!({"secret":"hidden"}),
        },
        Some(case.clone()),
        CancellationToken::new(),
    )
    .await
    .unwrap_err();
    assert_eq!(unknown.code, "MCP_UNKNOWN_TOOL");
    let cancel = CancellationToken::new();
    cancel.cancel();
    assert_eq!(
        call_tool_as(state.clone(), request, Some(case), cancel)
            .await
            .unwrap_err()
            .code,
        "CANCELLED"
    );
    let connection = state.get_connection().unwrap();
    let events = persistence_sqlite::repositories::AuditRepo::new(connection.session())
        .query(None, Some("mcp.tool.call"), 30, 0)
        .unwrap();
    assert_eq!(events.len(), 19);
    for event in events {
        assert_eq!(event.user_id, "http");
        assert!(!event.details.contains("private-input"));
        assert!(!event.details.contains("hidden"));
        let details: serde_json::Value = serde_json::from_str(&event.details).unwrap();
        assert_eq!(details["success"], false);
        assert!(details["requestId"].is_string());
        assert!(details["errorCode"].is_string());
    }
    let audit_waiters = state
        .mcp_host()
        .audit_waiters
        .clone()
        .acquire_many_owned(16)
        .await
        .unwrap();
    let overloaded = call_tool_as(
        state.clone(),
        ToolCallRequest {
            name: "unknown".into(),
            arguments: json!({}),
        },
        None,
        CancellationToken::new(),
    )
    .await
    .unwrap_err();
    assert_eq!(overloaded.code, "MCP_AUDIT_BUSY");
    drop(audit_waiters);
    drop(occupied);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn waiting_is_bounded_and_cancelled_waiters_release_capacity() {
    let admission = Arc::new(Admission::default());
    let permits = Arc::new(Semaphore::new(2));
    let occupied = permits.clone().acquire_many_owned(2).await.unwrap();
    let cancel = CancellationToken::new();
    let mut tasks = Vec::new();
    for _ in 0..16 {
        let (admission, permits, cancel) = (admission.clone(), permits.clone(), cancel.clone());
        tasks.push(tokio::spawn(async move {
            admission.acquire(permits, &cancel).await
        }));
    }
    wait_pending(&admission, 16).await;
    assert_eq!(
        admission
            .acquire(permits.clone(), &cancel)
            .await
            .unwrap_err()
            .code,
        "CONFLICT"
    );
    cancel.cancel();
    for task in tasks {
        assert_eq!(task.await.unwrap().unwrap_err().code, "CANCELLED");
    }
    assert_eq!(admission.pending_total(), 0);
    drop(occupied);
    assert_eq!(permits.available_permits(), 2);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn stopping_host_releases_queued_tool_and_listener() {
    let temporary = tempfile::tempdir().unwrap();
    let state = AppState::new(temporary.path().to_owned());
    let active = app_services::cases::create_case(temporary.path(), "Stopping host", None).unwrap();
    state.set_test_case(Some(active));
    let host = state.mcp_host();
    host.start_on(state.clone(), "127.0.0.1:0".parse().unwrap())
        .await
        .unwrap();
    let address = host.status().unwrap().listener.unwrap();
    let occupied = host.requests.clone().acquire_many_owned(2).await.unwrap();
    let queued = tokio::spawn(crate::mcp_host::call_tool(
        state.clone(),
        ToolCallRequest {
            name: "forensics.get_current_case".into(),
            arguments: json!({}),
        },
    ));
    wait_pending(&host.admission, 1).await;
    host.configure(
        state.clone(),
        domain::mcp::HostPolicy {
            enabled: false,
            disabled_tools: Default::default(),
        },
    )
    .await
    .unwrap();
    let result = tokio::time::timeout(std::time::Duration::from_secs(3), queued)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(result.unwrap_err().code, "CANCELLED");
    drop(occupied);
    assert_eq!(host.requests.available_permits(), 2);
    assert_eq!(host.metrics().queued_requests, 0);
    assert!(host.status().unwrap().listener.is_none());
    let _listener = tokio::net::TcpListener::bind(address).await.unwrap();
    assert!(state.try_case_transition().is_ok());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn queued_calls_cannot_follow_a_case_switch() {
    let temporary = tempfile::tempdir().unwrap();
    let state = AppState::default();
    // Only the case switch belongs inside the five-second admission window.
    let other = app_services::cases::create_case(temporary.path(), "Other case", None).unwrap();
    let active = app_services::cases::create_case(temporary.path(), "Queued case", None).unwrap();
    let case = CaseContext {
        case_id: active.meta.id.0.clone(),
        session_id: active.session_id.clone(),
    };
    state.set_test_case(Some(active));
    let occupied = state
        .mcp_host()
        .requests
        .clone()
        .acquire_many_owned(2)
        .await
        .unwrap();
    let queued_state = state.clone();
    let task = tokio::spawn(async move {
        call_tool_as(
            queued_state,
            ToolCallRequest {
                name: "forensics.get_current_case".into(),
                arguments: json!({}),
            },
            Some(case),
            CancellationToken::new(),
        )
        .await
        .unwrap_err()
    });
    wait_pending(&state.mcp_host().admission, 1).await;
    state.set_test_case(Some(other));
    drop(occupied);
    let result = task.await.unwrap();
    assert_eq!(result.code, "MCP_CASE_CHANGED");
    assert_eq!(state.mcp_host().admission.pending_total(), 0);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn cancellation_interrupts_sql() {
    let temporary = tempfile::tempdir().unwrap();
    let state = AppState::default();
    state.set_test_case(Some(
        app_services::cases::create_case(temporary.path(), "SQL cancellation", None).unwrap(),
    ));
    let cancel = CancellationToken::new();
    let invocation = Invocation::new(
        &state.case_session_reader(),
        &state.mcp_host().execution_cancel,
        None,
        cancel.clone(),
        "forensics.get_current_case",
    )
    .unwrap();
    let (ready, started) = tokio::sync::oneshot::channel();
    let task = tokio::task::spawn_blocking(move || {
        let mut conn = persistence_sqlite::CaseWriteSession::open_in_memory().unwrap();
        let _guard = invocation.interrupt_sql(&conn);
        persistence_sqlite::test_fixtures::run_interruptible_calculation(&mut conn, move || {
            ready.send(()).unwrap()
        })
    });
    started.await.unwrap();
    cancel.cancel();
    let result = tokio::time::timeout(std::time::Duration::from_secs(3), task)
        .await
        .unwrap()
        .unwrap();
    assert!(persistence_sqlite::test_fixtures::is_interrupt(
        &result.unwrap_err()
    ));
}
