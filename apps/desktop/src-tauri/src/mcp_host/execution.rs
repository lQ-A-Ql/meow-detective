use super::{audit, context::CaseContext, invocation::Invocation, HostContext};
use crate::state::ActiveCaseSnapshot;
use app_services::cases::{CaseReadAccess, CaseReadSession};
use domain::mcp::ToolCallRequest;
use mcp_adapter::{
    coded, execute_query, files_codec, is_known_tool, tool_response, HostOperation,
    McpHostFileQueryContext, McpHostQueryContext,
};
use serde_json::Value;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use transport::CommandError;
mod tasks;

pub(super) use tasks::{cancel_in_session, BackgroundTask};
use tasks::{cancel_job, start_content_index, start_report_export};

pub(super) async fn call_tool_as(
    state: impl Into<HostContext>,
    request: ToolCallRequest,
    case: Option<CaseContext>,
    cancel: CancellationToken,
) -> Result<Value, CommandError> {
    call_with_binding(state.into(), request, case, cancel, None).await
}

pub(super) async fn call_with_binding(
    state: HostContext,
    request: ToolCallRequest,
    case: Option<CaseContext>,
    cancel: CancellationToken,
    binding: Option<Arc<std::sync::OnceLock<BackgroundTask>>>,
) -> Result<Value, CommandError> {
    let known = is_known_tool(&request.name);
    let safe_name = if known {
        request.name.clone()
    } else {
        "unknown".into()
    };
    let actor = if case.is_some() { "http" } else { "desktop" }.into();
    let invocation = match Invocation::new(
        &state.cases,
        &state.host.execution_cancel,
        case,
        cancel,
        &request.name,
    ) {
        Ok(invocation) => Arc::new(invocation),
        Err(error) => return reject(state, None, actor, safe_name, error).await,
    };
    if !known {
        return reject(
            state,
            Some(invocation),
            actor,
            safe_name,
            coded(
                CommandError::invalid_input("未知的内置工具"),
                "MCP_UNKNOWN_TOOL",
            ),
        )
        .await;
    }
    if let Err(error) = invocation.check() {
        return reject(state, Some(invocation), actor, safe_name, error).await;
    }
    let permit = match state
        .host
        .admission
        .acquire(state.host.requests.clone(), &invocation.cancel)
        .await
    {
        Ok(permit) => permit,
        Err(error) => {
            let error = match error.code.as_str() {
                "CONFLICT" => coded(error, "MCP_QUEUE_FULL"),
                "TIMEOUT" => coded(error, "MCP_QUEUE_TIMEOUT"),
                _ => error,
            };
            return reject(state, Some(invocation), actor, safe_name, error).await;
        }
    };
    let metrics = CallMetricsGuard::new(state.host.clone());
    let (worker_state, worker_invocation) = (state.clone(), invocation.clone());
    match tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let result = execute_for_active_case(
            &worker_state,
            &request,
            &worker_invocation,
            binding.as_deref(),
        );
        metrics.finish(
            result.is_ok(),
            result
                .as_ref()
                .is_err_and(|error| error.category == "cancelled"),
        );
        result
    })
    .await
    {
        Ok(result) => result,
        Err(error) => {
            reject(
                state,
                Some(invocation),
                actor,
                safe_name,
                CommandError::from_join_error(error),
            )
            .await
        }
    }
}

async fn reject(
    state: HostContext,
    invocation: Option<Arc<Invocation>>,
    actor: String,
    tool: String,
    error: CommandError,
) -> Result<Value, CommandError> {
    let waiting = match state.host.audit_waiters.clone().try_acquire_owned() {
        Ok(waiting) => waiting,
        Err(_) => {
            let response = Err(coded(
                CommandError::conflict("MCP 审计请求容量已满，请稍后重试"),
                "MCP_AUDIT_BUSY",
            ));
            audit::record_detached(invocation.as_deref(), &actor, &tool, &response);
            return response;
        }
    };
    let permit = match tokio::time::timeout(
        std::time::Duration::from_secs(1),
        state.host.audit_requests.clone().acquire_owned(),
    )
    .await
    {
        Ok(Ok(permit)) => permit,
        _ => {
            let response = Err(coded(
                CommandError::conflict("MCP 审计请求容量已满，请稍后重试"),
                "MCP_AUDIT_BUSY",
            ));
            audit::record_detached(invocation.as_deref(), &actor, &tool, &response);
            return response;
        }
    };
    drop(waiting);
    tokio::task::spawn_blocking(move || {
        let _permit = permit;
        let response = Err(error);
        audit::record(
            &state.cases,
            invocation.as_deref(),
            &actor,
            &tool,
            &response,
        )?;
        response
    })
    .await
    .map_err(CommandError::from_join_error)?
}

fn execute_for_active_case(
    state: &HostContext,
    request: &ToolCallRequest,
    invocation: &Invocation,
    binding: Option<&std::sync::OnceLock<BackgroundTask>>,
) -> Result<Value, CommandError> {
    let active = match state.cases.snapshot() {
        Ok(Some(active))
            if active.case_id == invocation.case_id
                && active.session_id == invocation.session_id =>
        {
            active
        }
        result => {
            let error = match result {
                Err(error) => error,
                _ => coded(
                    CommandError::conflict("案件上下文已失效"),
                    "MCP_CASE_CHANGED",
                ),
            };
            let response = Err(error);
            audit::record_detached(
                Some(invocation),
                &invocation.actor,
                &request.name,
                &response,
            );
            return response;
        }
    };
    if mcp_adapter::is_background_task(&request.name) {
        return with_task_audit(
            || audit::record_task_attempt(&active, invocation, &request.name),
            || query_active_case(state, request, invocation, &active, binding),
            |response| audit::record_for_active(&active, invocation, &request.name, response),
        );
    }
    let response = query_active_case(state, request, invocation, &active, binding);
    audit::record_for_active(&active, invocation, &request.name, &response)?;
    // An admitted MCP task has no file session. Keep the result available so
    // its monitor can forward cancellation and observe the actual terminal state.
    if response.is_ok() && binding.and_then(std::sync::OnceLock::get).is_none() {
        invocation.publish_file_session()?;
    }
    response
}

fn with_task_audit<T>(
    record_attempt: impl FnOnce() -> Result<(), CommandError>,
    dispatch: impl FnOnce() -> Result<T, CommandError>,
    record_outcome: impl FnOnce(&Result<T, CommandError>) -> Result<(), CommandError>,
) -> Result<T, CommandError> {
    // Persist an audit entry before any new or recovered Job can be dispatched.
    record_attempt()?;
    let outcome = dispatch();
    // An unavailable outcome audit must not replace the accepted Job result.
    // The request is already durably audited and can still be monitored.
    if let Err(error) = record_outcome(&outcome) {
        tracing::warn!(code = %error.code, "Could not record MCP task dispatch outcome");
    }
    outcome
}

fn query_active_case(
    state: &HostContext,
    request: &ToolCallRequest,
    invocation: &Invocation,
    active: &ActiveCaseSnapshot,
    binding: Option<&std::sync::OnceLock<BackgroundTask>>,
) -> Result<Value, CommandError> {
    invocation.check()?;
    if !state
        .host
        .tool_enabled(&request.name)
        .map_err(CommandError::from_typed_service_error)?
    {
        return Err(coded(
            CommandError::security("工具或 MCP 服务已禁用"),
            "MCP_TOOL_DISABLED",
        ));
    }
    match mcp_adapter::host_operation(&request.name) {
        Some(HostOperation::CancelJob) => return cancel_job(state, active, request),
        Some(HostOperation::Metrics) => {
            let metrics = transport::mcp_management::metrics(state.host.metrics());
            return transport::proto_json::to_value("meow.mcp.v1.HostMetrics", &metrics)
                .map_err(|error| CommandError::internal(error.to_string()));
        }
        Some(HostOperation::StartContentIndex) => {
            return start_content_index(state, active, request, invocation, binding)
        }
        Some(HostOperation::StartReportExport) => {
            return start_report_export(state, active, request, invocation, binding)
        }
        Some(HostOperation::ExtractFile) => {
            return dispatch_extract_file(state, active, request, invocation)
        }
        None => {}
    }
    let _scope = invocation.reads.enter();
    let conn = CaseReadSession::open(&active.db_path())
        .map_err(|_| CommandError::internal("无法读取当前案件"))?;
    let _interrupt = invocation.interrupt_sql(&conn);
    let query = McpHostQueryContext::new(
        &app_services::cases::CaseOperations,
        conn.read(),
        &active.case_root,
        &active.meta,
    )
    .map_err(CommandError::from_typed_service_error)?;
    let result = execute_query(
        McpHostFileQueryContext {
            query,
            preview_runtime: &state.tasks.preview,
            bitlocker_runtime: &state.tasks.bitlocker,
            registry_browser: &state.tasks.registry,
        },
        request,
        |handle| {
            let service = app_services::evidence::EvidenceService::new(
                state.tasks.preview.clone(),
                state.tasks.bitlocker.clone(),
            );
            invocation
                .track_file_session(service, active.meta.id.clone(), handle)
                .map_err(|error| mcp_adapter::McpHostServiceError::Invalid(error.message))
        },
    );
    invocation.check()?;
    tool_response(result)
}

fn dispatch_extract_file(
    state: &HostContext,
    active: &ActiveCaseSnapshot,
    request: &ToolCallRequest,
    invocation: &Invocation,
) -> Result<Value, CommandError> {
    let _scope = invocation.reads.enter();
    invocation.check()?;
    let file_request = files_codec::extraction_request(&request.arguments)
        .map_err(CommandError::from_typed_service_error)?;
    let conn = app_services::cases::open_existing_case_db(&active.db_path())
        .map_err(CommandError::from_typed_service_error)?;
    let result = files_codec::extract_file(
        &app_services::cases::CaseOperations,
        mcp_adapter::FileRuntime {
            preview: &state.tasks.preview,
            bitlocker: &state.tasks.bitlocker,
        },
        &mcp_adapter::FileWriteCase::new(&conn, &active.case_root, &active.meta.id)
            .map_err(CommandError::from_typed_service_error)?,
        invocation.http,
        &file_request,
    );
    invocation.check()?;
    tool_response(result)
}

struct CallMetricsGuard {
    runtime: Arc<crate::mcp_host::McpHostRuntime>,
    started: std::time::Instant,
    finished: bool,
}

impl CallMetricsGuard {
    fn new(runtime: Arc<crate::mcp_host::McpHostRuntime>) -> Self {
        runtime.begin_request();
        Self {
            runtime,
            started: std::time::Instant::now(),
            finished: false,
        }
    }

    fn finish(mut self, success: bool, cancelled: bool) {
        self.finished = true;
        self.runtime.finish_request(
            success,
            cancelled,
            self.started.elapsed().as_millis() as u64,
        );
    }
}

impl Drop for CallMetricsGuard {
    fn drop(&mut self) {
        if !self.finished {
            self.runtime
                .finish_request(false, false, self.started.elapsed().as_millis() as u64);
        }
    }
}

#[cfg(test)]
#[path = "../../tests/unit/mcp_host/execution.rs"]
mod tests;
