use super::super::{invocation::Invocation, result::tool_response};
use crate::{commands::command_support::ActiveCaseSnapshot, state::AppState};
use app_services::mcp_host_service::task_submission::{self, TaskSubmission};
use domain::{mcp::ToolCallRequest, report::ReportFormat};
use serde_json::Value;
use transport::{proto::meow::mcp::v1 as wire, CommandError};

pub(super) fn cancel_job(
    state: &AppState,
    active: &ActiveCaseSnapshot,
    request: &ToolCallRequest,
) -> Result<Value, CommandError> {
    let input: wire::HostJobRequest =
        transport::proto_json::from_value("meow.mcp.v1.HostJobRequest", request.arguments.clone())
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
    let result = wire::CancelHostJobResult {
        job_id: input.job_id,
        cancel_requested: changed,
        status: job.status.as_str().into(),
    };
    transport::proto_json::to_value("meow.mcp.v1.CancelHostJobResult", &result)
        .map_err(CommandError::from_service_error)
}

pub(super) fn start_content_index(
    state: &AppState,
    active: &ActiveCaseSnapshot,
    request: &ToolCallRequest,
    invocation: &Invocation,
) -> Result<Value, CommandError> {
    let input: wire::StartContentIndexRequest = transport::proto_json::from_value(
        "meow.mcp.v1.StartContentIndexRequest",
        request.arguments.clone(),
    )
    .map_err(|_| CommandError::invalid_input("内容索引数据源无效"))?;
    if input.data_source_id.trim().is_empty()
        || input
            .idempotency_key
            .as_ref()
            .is_some_and(|key| key.is_empty() || key.len() > 128)
    {
        return Err(CommandError::invalid_input("内容索引数据源或幂等键无效"));
    }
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
    let task = transport::evidence_tasks::task_to_proto(task)?;
    tool_response(Ok(transport::proto_json::to_value(
        "meow.tasks.v1.EvidenceTask",
        &task,
    )
    .map_err(CommandError::from_service_error)?))
}

pub(super) fn start_report_export(
    state: &AppState,
    active: &ActiveCaseSnapshot,
    request: &ToolCallRequest,
    invocation: &Invocation,
) -> Result<Value, CommandError> {
    let input: wire::StartReportExportRequest = transport::proto_json::from_value(
        "meow.mcp.v1.StartReportExportRequest",
        request.arguments.clone(),
    )
    .map_err(|_| CommandError::invalid_input("报告导出参数无效"))?;
    if input
        .idempotency_key
        .as_ref()
        .is_some_and(|key| key.is_empty() || key.len() > 128)
    {
        return Err(CommandError::invalid_input("报告幂等键无效"));
    }
    if input.template_id != "report-summary" {
        return Err(CommandError::invalid_input("报告模板无效"));
    }
    let format = match input.format.as_str() {
        "html" => ReportFormat::Html,
        "csv" => ReportFormat::Csv,
        "json" => ReportFormat::Json,
        "markdown" => ReportFormat::Markdown,
        _ => return Err(CommandError::invalid_input("报告格式无效")),
    };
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
        format,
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
        transport::jobs::snapshot_json(
            app_services::job_service::get_job_from_db(&connection, &admitted.job_id)
                .map_err(CommandError::from_typed_service_error)?,
        )?
    };
    tool_response(Ok(value))
}
