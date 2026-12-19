use super::{
    audit,
    context::CaseContext,
    invocation::Invocation,
    result::{coded, tool_response},
};
use crate::state::snapshot_active_case;
use crate::state::ActiveCaseSnapshot;
use crate::state::AppState;
use app_services::cases::{CaseReadAccess, CaseReadSession};
use domain::mcp::ToolCallRequest;
use mcp_adapter::{
    execute_analysis_tool, execute_file_tool, execute_tool, is_known_tool,
    McpHostAnalysisQueryContext, McpHostFileQueryContext, McpHostQueryContext,
};
use serde_json::Value;
use std::sync::Arc;
use tokio_util::sync::CancellationToken;
use transport::CommandError;
mod files_codec;
mod report_codec;
mod tasks;

pub(super) use tasks::{cancel_in_session, BackgroundTask};
use tasks::{cancel_job, start_content_index, start_report_export};

pub async fn call_tool(state: AppState, request: ToolCallRequest) -> Result<Value, CommandError> {
    call_tool_as(state, request, None, CancellationToken::new()).await
}

pub(super) async fn call_tool_as(
    state: AppState,
    request: ToolCallRequest,
    case: Option<CaseContext>,
    cancel: CancellationToken,
) -> Result<Value, CommandError> {
    call_with_binding(state, request, case, cancel, None).await
}

pub(super) async fn call_with_binding(
    state: AppState,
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
        &state,
        case,
        cancel,
        matches!(
            request.name.as_str(),
            "forensics.read_file" | "forensics.analyze_image_steg"
        ),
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
        .mcp_host()
        .admission
        .acquire(state.mcp_host().requests.clone(), &invocation.cancel)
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
    let metrics = CallMetricsGuard::new(state.mcp_host().clone());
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
    state: AppState,
    invocation: Option<Arc<Invocation>>,
    actor: String,
    tool: String,
    error: CommandError,
) -> Result<Value, CommandError> {
    let waiting = match state.mcp_host().audit_waiters.clone().try_acquire_owned() {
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
        state.mcp_host().audit_requests.clone().acquire_owned(),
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
        audit::record(&state, invocation.as_deref(), &actor, &tool, &response)?;
        response
    })
    .await
    .map_err(CommandError::from_join_error)?
}

fn execute_for_active_case(
    state: &AppState,
    request: &ToolCallRequest,
    invocation: &Invocation,
    binding: Option<&std::sync::OnceLock<BackgroundTask>>,
) -> Result<Value, CommandError> {
    let active = match snapshot_active_case(state) {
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
    if matches!(
        request.name.as_str(),
        "forensics.start_content_index" | "forensics.start_report_export"
    ) {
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
    state: &AppState,
    request: &ToolCallRequest,
    invocation: &Invocation,
    active: &ActiveCaseSnapshot,
    binding: Option<&std::sync::OnceLock<BackgroundTask>>,
) -> Result<Value, CommandError> {
    invocation.check()?;
    if !state
        .mcp_host()
        .tool_enabled(&request.name)
        .map_err(CommandError::from_typed_service_error)?
    {
        return Err(coded(
            CommandError::security("工具或 MCP 服务已禁用"),
            "MCP_TOOL_DISABLED",
        ));
    }
    if request.name == "forensics.cancel_job" {
        return cancel_job(state, active, request);
    }
    if request.name == "forensics.get_mcp_metrics" {
        let metrics = transport::mcp_management::metrics(state.mcp_host().metrics());
        return transport::proto_json::to_value("meow.mcp.v1.HostMetrics", &metrics)
            .map_err(|error| CommandError::internal(error.to_string()));
    }
    if request.name == "forensics.start_content_index" {
        return start_content_index(state, active, request, invocation, binding);
    }
    if request.name == "forensics.start_report_export" {
        return start_report_export(state, active, request, invocation, binding);
    }
    if request.name == "forensics.extract_file" {
        return dispatch_extract_file(state, active, request, invocation);
    }
    let _scope = invocation.reads.enter();
    let conn = CaseReadSession::open(&active.db_path())
        .map_err(|_| CommandError::internal("无法读取当前案件"))?;
    let _interrupt = invocation.interrupt_sql(&conn);
    let result = dispatch_tool(
        state,
        McpHostQueryContext {
            operations: &app_services::cases::CaseOperations,
            connection: conn.read(),
            case_root: &active.case_root,
            case_meta: &active.meta,
        },
        request,
        None,
        invocation,
    );
    invocation.check()?;
    tool_response(result)
}

fn dispatch_extract_file(
    state: &AppState,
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
    let destination = if invocation.http {
        Some(
            mcp_adapter::resolve_export_destination(
                &app_services::cases::CaseOperations,
                &conn,
                &active.case_root,
                &active.meta.id,
                &file_request,
            )
            .map_err(CommandError::from_typed_service_error)?,
        )
    } else {
        None
    };
    let result = files_codec::extract_file(
        McpHostFileQueryContext {
            query: McpHostQueryContext {
                operations: &app_services::cases::CaseOperations,
                connection: conn.read(),
                case_root: &active.case_root,
                case_meta: &active.meta,
            },
            preview_runtime: state.preview_runtime(),
            bitlocker_runtime: state.bitlocker_runtime(),
            registry_browser: state.registry_browser(),
            managed_destination: destination.as_deref(),
        },
        &conn,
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

fn dispatch_tool(
    state: &AppState,
    context: McpHostQueryContext<'_>,
    request: &ToolCallRequest,
    managed_destination: Option<&std::path::Path>,
    invocation: &Invocation,
) -> Result<serde_json::Value, mcp_adapter::McpHostServiceError> {
    if request.name == "forensics.get_analysis_report" {
        return report_codec::execute(&context, &request.arguments);
    }
    if matches!(
        request.name.as_str(),
        "forensics.get_timeline_events"
            | "forensics.get_timeline_event"
            | "forensics.get_timeline_facets"
    ) {
        return execute_tool(context, &request.name, &request.arguments);
    }
    if matches!(
        request.name.as_str(),
        "forensics.read_file"
            | "forensics.close_file"
            | "forensics.list_files"
            | "forensics.get_file_metadata"
            | "forensics.analyze_image_steg"
    ) {
        return files_codec::execute(
            McpHostFileQueryContext {
                query: context,
                preview_runtime: state.preview_runtime(),
                bitlocker_runtime: state.bitlocker_runtime(),
                registry_browser: state.registry_browser(),
                managed_destination,
            },
            &request.name,
            &request.arguments,
            invocation,
        );
    }
    if matches!(
        request.name.as_str(),
        "forensics.open_registry_hive"
            | "forensics.resolve_registry_key"
            | "forensics.list_registry_subkeys"
            | "forensics.list_registry_values"
            | "forensics.read_registry_value_range"
            | "forensics.close_registry_hive"
    ) {
        return execute_file_tool(
            McpHostFileQueryContext {
                query: context,
                preview_runtime: state.preview_runtime(),
                bitlocker_runtime: state.bitlocker_runtime(),
                registry_browser: state.registry_browser(),
                managed_destination,
            },
            &request.name,
            &request.arguments,
        );
    }
    if is_analysis_tool(&request.name) {
        let runtime = app_services::analysis::AnalysisSourceReadRuntime::with_bitlocker_runtime(
            state.bitlocker_runtime().clone(),
        );
        return execute_analysis_tool(
            McpHostAnalysisQueryContext {
                query: context,
                runtime: &runtime,
            },
            &request.name,
            &request.arguments,
        );
    }
    execute_tool(context, &request.name, &request.arguments)
}

fn is_analysis_tool(name: &str) -> bool {
    matches!(
        name,
        "forensics.get_analysis_system_info"
            | "forensics.get_evidence_classification_summary"
            | "forensics.get_file_classification_board"
            | "forensics.get_registry_summary"
            | "forensics.get_registry_structured_summary"
            | "forensics.get_browser_history_summary"
            | "forensics.get_email_summary"
            | "forensics.get_event_log_events"
            | "forensics.get_linux_artifact_summary"
            | "forensics.list_linux_services"
            | "forensics.list_docker_containers"
            | "forensics.list_docker_images"
            | "forensics.get_android_device_info"
            | "forensics.get_android_package_summary"
            | "forensics.get_plugin_family_entries"
            | "forensics.get_analysis_report"
            | "forensics.get_case_overview"
            | "forensics.get_correlation_snapshot"
            | "forensics.query_graph"
            | "forensics.get_provenance_chain"
    )
}

#[cfg(test)]
mod task_audit_tests {
    use super::*;

    #[test]
    fn audit_attempt_failure_prevents_dispatch() {
        let result: Result<(), _> = with_task_audit(
            || Err(CommandError::internal("audit unavailable")),
            || panic!("must not dispatch an unaudited task"),
            |_| panic!("no dispatch outcome to audit"),
        );
        assert!(result.is_err());
    }

    #[test]
    fn audit_outcome_failure_preserves_an_accepted_job() {
        let result = with_task_audit(
            || Ok(()),
            || Ok("accepted-job"),
            |outcome| {
                assert_eq!(outcome.as_ref().unwrap(), &"accepted-job");
                Err(CommandError::internal("audit unavailable"))
            },
        );
        assert_eq!(result.unwrap(), "accepted-job");
    }
}
