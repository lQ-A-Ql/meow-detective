use super::super::{invocation::Invocation, result::tool_response};
use crate::{commands::command_support::ActiveCaseSnapshot, state::AppState};
use app_services::mcp_host_service::task_submission::{self, TaskSubmission};
use transport::{
    dto::mcp_host::{
        McpHostJobRequestDto, McpHostStartContentIndexRequestDto,
        McpHostStartReportExportRequestDto, McpHostToolCallRequestDto, McpHostToolCallResultDto,
    },
    CommandError,
};

pub(super) fn cancel_job(
    state: &AppState,
    active: &ActiveCaseSnapshot,
    request: &McpHostToolCallRequestDto,
) -> Result<McpHostToolCallResultDto, CommandError> {
    let input: McpHostJobRequestDto = serde_json::from_value(request.arguments.clone())
        .map_err(|_| CommandError::invalid_input("任务标识无效"))?;
    let connection = source_kernel::connection::open_existing_case_db(&active.db_path())
        .map_err(source_kernel::connection::command_error_from_db)?;
    let job_id = domain::JobId(input.job_id.clone());
    let changed = app_services::job_service::request_cancellation(
        &connection,
        &job_id,
        "Cancellation requested by MCP client",
    )
    .map_err(CommandError::from_typed_service_error)?;
    if changed {
        state.task_manager.cancel(&input.job_id);
    }
    let job = app_services::job_service::get_job_from_db(&connection, &job_id)
        .map_err(CommandError::from_typed_service_error)?;
    Ok(tool_response(Ok(serde_json::json!({
        "jobId": input.job_id, "cancelRequested": changed, "status": job.status,
    }))))
}

pub(super) fn start_content_index(
    state: &AppState,
    active: &ActiveCaseSnapshot,
    request: &McpHostToolCallRequestDto,
    invocation: &Invocation,
) -> Result<McpHostToolCallResultDto, CommandError> {
    let input: McpHostStartContentIndexRequestDto =
        serde_json::from_value(request.arguments.clone())
            .map_err(|_| CommandError::invalid_input("内容索引数据源无效"))?;
    let connection = source_kernel::connection::open_existing_case_db(&active.db_path())
        .map_err(source_kernel::connection::command_error_from_db)?;
    let plan = task_submission::content(
        TaskSubmission {
            connection: &connection,
            root: &active.case_root,
            case_id: &active.meta.id,
            session_id: &active.session_id,
            principal_id: &invocation.actor,
            idempotency_key: input.idempotency_key.as_deref(),
        },
        &input.data_source_id,
    )?;
    let app = state
        .app_handle()
        .ok_or_else(|| CommandError::internal("桌面应用句柄尚未初始化"))?;
    let task = crate::evidence_task_jobs::launch(state.clone(), app, active.clone(), plan)?;
    Ok(tool_response(Ok(
        serde_json::to_value(task).map_err(CommandError::from_service_error)?
    )))
}

pub(super) fn start_report_export(
    state: &AppState,
    active: &ActiveCaseSnapshot,
    request: &McpHostToolCallRequestDto,
    invocation: &Invocation,
) -> Result<McpHostToolCallResultDto, CommandError> {
    let input: McpHostStartReportExportRequestDto =
        serde_json::from_value(request.arguments.clone())
            .map_err(|_| CommandError::invalid_input("报告导出参数无效"))?;
    let connection = source_kernel::connection::open_existing_case_db(&active.db_path())
        .map_err(source_kernel::connection::command_error_from_db)?;
    let admitted = task_submission::report(
        TaskSubmission {
            connection: &connection,
            root: &active.case_root,
            case_id: &active.meta.id,
            session_id: &active.session_id,
            principal_id: &invocation.actor,
            idempotency_key: input.idempotency_key.as_deref(),
        },
        &input,
    )?;
    if admitted.launch {
        crate::mcp_report_task::start_existing(
            state,
            &active.meta,
            &active.case_root,
            admitted.request,
            admitted.job_id.0.clone(),
        )?;
    }
    let value = if admitted.created {
        serde_json::json!({"jobId":admitted.job_id.0,"kind":"Report export","status":"pending"})
    } else {
        serde_json::to_value(
            app_services::job_service::get_job_from_db(&connection, &admitted.job_id)
                .map_err(CommandError::from_typed_service_error)?,
        )
        .map_err(CommandError::from_service_error)?
    };
    Ok(tool_response(Ok(value)))
}
