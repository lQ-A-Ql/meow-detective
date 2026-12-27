use super::super::{invocation::Invocation, HostContext};
use crate::state::ActiveCaseSnapshot;
use app_services::import::cancel_owned_run;
use app_services::tasks::{resolve_job_owner, JobOwner};
use domain::{mcp::ToolCallRequest, report::ReportFormat};
use mcp_adapter::task_submission::{self, TaskSubmission};
use mcp_adapter::tool_response;
use serde_json::Value;
use std::sync::OnceLock;
use transport::{proto::meow::mcp::v1 as wire, CommandError};

#[derive(Clone)]
pub(in crate::mcp_host) enum BackgroundTask {
    Evidence(String),
    Report(domain::JobId),
}

pub(super) fn cancel_job(
    state: &HostContext,
    active: &ActiveCaseSnapshot,
    request: &ToolCallRequest,
) -> Result<Value, CommandError> {
    let input: wire::HostJobRequest =
        transport::proto_json::from_value("meow.mcp.v1.HostJobRequest", request.arguments.clone())
            .map_err(|_| CommandError::invalid_input("任务标识无效"))?;
    let job_id = domain::JobId(input.job_id);
    if job_id.0.trim().is_empty() || job_id.0.len() > 128 {
        return Err(CommandError::invalid_input("Invalid job ID"));
    }
    let result = cancel_in_session(state, active, &job_id)?;
    transport::proto_json::to_value("meow.mcp.v1.CancelHostJobResult", &result)
        .map_err(|error| CommandError::internal(error.to_string()))
}

pub(in crate::mcp_host) fn cancel_in_session(
    state: &HostContext,
    active: &ActiveCaseSnapshot,
    job_id: &domain::JobId,
) -> Result<wire::CancelHostJobResult, CommandError> {
    state.cases.with_active_case(active, |case| {
        let mut connection = case
            .write_session()
            .map_err(CommandError::from_typed_service_error)?;
        let changed = cancel_job_owner(state, case, &mut connection, job_id)?;
        let job = app_services::tasks::get_job_from_db(&*connection, job_id)
            .map_err(CommandError::from_typed_service_error)?;
        Ok(wire::CancelHostJobResult {
            job_id: job_id.0.clone(),
            cancel_requested: changed,
            status: job.status.as_str().into(),
        })
    })
}

fn cancel_job_owner(
    state: &HostContext,
    case: &app_services::cases::ActiveCase,
    connection: &mut app_services::cases::CaseWriteSession,
    job_id: &domain::JobId,
) -> Result<bool, CommandError> {
    match resolve_job_owner(connection, &case.meta.id.0, job_id)
        .map_err(CommandError::from_typed_service_error)?
    {
        JobOwner::Structure(owner) => {
            if owner.key.case_id != case.meta.id.0 {
                return Err(CommandError::conflict("Case context changed"));
            }
            return cancel_owned_run(
                &state.tasks.manager,
                connection,
                &case.case_root,
                &owner,
                state.tasks.capabilities.as_ref(),
            )
            .map_err(CommandError::from_typed_service_error);
        }
        JobOwner::Evidence => {
            let (_, changed) = crate::evidence_task_jobs::cancel_in_case(
                &state.tasks.manager,
                connection,
                &case.meta.id,
                &job_id.0,
            )?;
            return Ok(changed);
        }
        JobOwner::Other => {}
    }
    let changed = app_services::tasks::request_cancellation(
        connection,
        job_id,
        "Cancellation requested by MCP client",
    )
    .map_err(CommandError::from_typed_service_error)?;
    if changed {
        state.tasks.manager.cancel(&job_id.0);
    }
    Ok(changed)
}

pub(super) fn start_content_index(
    state: &HostContext,
    active: &ActiveCaseSnapshot,
    request: &ToolCallRequest,
    invocation: &Invocation,
    binding: Option<&OnceLock<BackgroundTask>>,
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
    let app = state
        .events
        .get()
        .cloned()
        .ok_or_else(|| CommandError::internal("桌面应用句柄尚未初始化"))?;
    let mut connection = app_services::cases::open_existing_case_db(&active.db_path())
        .map_err(CommandError::from_typed_service_error)?;
    let plan = task_submission::content(
        &app_services::cases::CaseOperations,
        TaskSubmission::new(
            &mut connection,
            &active.case_root,
            &active.meta.id,
            &active.session_id,
            &invocation.actor,
            input.idempotency_key.as_deref(),
        )
        .map_err(CommandError::from_typed_service_error)?,
        &input.data_source_id,
    )?;
    if let Some(binding) = binding {
        binding.get_or_init(|| BackgroundTask::Evidence(plan.task.task_id.clone()));
    }
    let task_id = domain::JobId(plan.task.task_id.clone());
    let task = crate::evidence_task_jobs::launch_with_origin(
        state.tasks.clone(),
        app,
        active.clone(),
        plan,
        &mut connection,
        crate::job_admission::Origin::Direct,
    )
    .map_err(|error| retry_settlement(state, active, &task_id, error))?;
    let task = transport::evidence_tasks::task_to_proto(task)?;
    tool_response(Ok(transport::proto_json::to_value(
        "meow.tasks.v1.EvidenceTask",
        &task,
    )
    .map_err(|error| CommandError::internal(error.to_string()))?))
}

pub(super) fn start_report_export(
    state: &HostContext,
    active: &ActiveCaseSnapshot,
    request: &ToolCallRequest,
    invocation: &Invocation,
    binding: Option<&OnceLock<BackgroundTask>>,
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
    let mut connection = app_services::cases::open_existing_case_db(&active.db_path())
        .map_err(CommandError::from_typed_service_error)?;
    let admitted = task_submission::report(
        &app_services::cases::CaseOperations,
        TaskSubmission::new(
            &mut connection,
            &active.case_root,
            &active.meta.id,
            &active.session_id,
            &invocation.actor,
            input.idempotency_key.as_deref(),
        )
        .map_err(CommandError::from_typed_service_error)?,
        format,
    )?;
    if let Some(binding) = binding {
        binding.get_or_init(|| BackgroundTask::Report(admitted.job_id.clone()));
    }
    if admitted.launch {
        crate::mcp_report_task::start_existing(
            &state.tasks.manager,
            &active.meta,
            &active.case_root,
            admitted.request,
            admitted.job_id.0.clone(),
            &mut connection,
            crate::job_admission::Origin::Direct,
        )
        .map_err(|error| retry_settlement(state, active, &admitted.job_id, error))?;
    }
    let snapshot =
        app_services::tasks::get_job_from_db(&connection, &admitted.job_id).map_err(|error| {
            let mut error = CommandError::from_typed_service_error(error);
            error.details = Some(Box::new(serde_json::json!({"jobId":admitted.job_id.0})));
            error
        })?;
    let value = if admitted.created {
        serde_json::json!({"jobId":admitted.job_id.0,"kind":"Report export","status":snapshot.status.as_str()})
    } else {
        transport::jobs::snapshot_json(snapshot)?
    };
    tool_response(Ok(value))
}

fn retry_settlement(
    state: &HostContext,
    active: &ActiveCaseSnapshot,
    job: &domain::JobId,
    error: CommandError,
) -> CommandError {
    if error.code == "DISPATCH_SETTLEMENT_PENDING" {
        super::super::recovery::defer_settlement(state.cases.clone(), active, job.clone());
    }
    error
}
