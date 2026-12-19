use super::super::{
    audit,
    context::CaseContext,
    execution::{call_with_binding, cancel_in_session, BackgroundTask},
};
use crate::state::AppState;
use rmcp::{
    model::CallToolResult,
    task_manager::{TaskContext, TaskExit},
    ErrorData,
};
use serde_json::Value;
use std::{
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

pub(super) async fn run(
    state: AppState,
    case: CaseContext,
    request: domain::mcp::ToolCallRequest,
    task_context: TaskContext,
) -> Result<CallToolResult, TaskExit> {
    // Keep the committed ID even if launch, encoding or auditing subsequently fails.
    let binding = Arc::new(OnceLock::new());
    let cancellation = CancellationToken::new();
    let worker = call_with_binding(
        state.clone(),
        request,
        Some(case.clone()),
        cancellation.clone(),
        Some(binding.clone()),
    );
    tokio::pin!(worker);
    let result = tokio::select! {
        biased;
        _ = task_context.cancelled() => {
            cancellation.cancel();
            worker.await
        }
        result = &mut worker => result,
    };
    match result {
        Ok(result) => {
            let task = binding
                .get()
                .ok_or_else(|| ErrorData::internal_error("Missing task binding", None))?;
            let result =
                wait_for_background_task(&state, &case, result, task, &task_context).await?;
            Ok(CallToolResult::structured(result))
        }
        Err(error) if task_context.is_cancel_requested() => Err(cancel_during_submission(
            &state,
            &case,
            binding.get(),
            error,
        )),
        Err(error) => Ok(super::error_response(error)),
    }
}

fn cancel_during_submission(
    state: &AppState,
    case: &CaseContext,
    task: Option<&BackgroundTask>,
    error: transport::CommandError,
) -> TaskExit {
    if let Some(task) = task {
        if let Err(exit) = cancel_background_task(state, case, task) {
            return exit;
        }
    }
    if error.category == "cancelled" {
        TaskExit::Cancelled
    } else {
        TaskExit::Error(ErrorData::internal_error("Task submission failed", None))
    }
}

async fn wait_for_background_task(
    state: &AppState,
    case: &CaseContext,
    mut result: Value,
    task: &BackgroundTask,
    task_context: &TaskContext,
) -> Result<Value, TaskExit> {
    let mut cancel_sent = false;
    loop {
        if !cancel_sent && task_context.is_cancel_requested() {
            cancel_background_task(state, case, task)?;
            cancel_sent = true;
        }
        let (status, snapshot) = read_background_task(state, case, task)?;
        if status == "cancelled" {
            return Err(TaskExit::Cancelled);
        }
        if matches!(status.as_str(), "completed" | "failed" | "warning") {
            let data = result.as_object_mut().ok_or_else(|| {
                TaskExit::Error(ErrorData::internal_error("任务结果不可用", None))
            })?;
            data.insert("status".into(), serde_json::Value::String(status));
            data.insert("task".into(), snapshot);
            return Ok(result);
        }
        tokio::select! {
            _ = task_context.cancelled(), if !cancel_sent => {}
            _ = tokio::time::sleep(Duration::from_millis(250)) => {}
        }
    }
}

fn read_background_task(
    state: &AppState,
    case: &CaseContext,
    task: &BackgroundTask,
) -> Result<(String, serde_json::Value), TaskExit> {
    let active = crate::state::require_active_case(state)
        .map_err(|_| TaskExit::Error(ErrorData::internal_error("案件状态不可用", None)))?;
    if active.case_id != case.case_id || active.session_id != case.session_id {
        return Err(TaskExit::Error(ErrorData::invalid_request(
            "案件上下文已失效",
            None,
        )));
    }
    let connection = app_services::cases::open_existing_case_db(&active.db_path())
        .map_err(|_| TaskExit::Error(ErrorData::internal_error("任务状态不可用", None)))?;
    match task {
        BackgroundTask::Report(job_id) => {
            let snapshot = app_services::tasks::get_job_from_db(&connection, job_id)
                .map_err(|_| TaskExit::Error(ErrorData::invalid_request("任务不可用", None)))?;
            Ok((
                snapshot.status.as_str().to_owned(),
                transport::jobs::snapshot_json(snapshot).map_err(|_| {
                    TaskExit::Error(ErrorData::internal_error("任务结果不可用", None))
                })?,
            ))
        }
        BackgroundTask::Evidence(task_id) => {
            let snapshot = app_services::tasks::get(&connection, &active.meta.id, task_id)
                .map_err(|_| TaskExit::Error(ErrorData::invalid_request("任务不可用", None)))?;
            Ok((
                snapshot.state.as_str().to_owned(),
                transport::evidence_tasks::task_to_proto(snapshot)
                    .map_err(|_| TaskExit::Error(ErrorData::internal_error("任务结果不可用", None)))
                    .and_then(|message| {
                        transport::proto_json::to_value("meow.tasks.v1.EvidenceTask", &message)
                            .map_err(|_| {
                                TaskExit::Error(ErrorData::internal_error("任务结果不可用", None))
                            })
                    })?,
            ))
        }
    }
}

fn cancel_background_task(
    state: &AppState,
    case: &CaseContext,
    task: &BackgroundTask,
) -> Result<(), TaskExit> {
    let result = crate::state::require_active_case(state).and_then(|active| {
        if active.case_id != case.case_id || active.session_id != case.session_id {
            return Err(transport::CommandError::conflict("Case context changed"));
        }
        let job_id = match task {
            BackgroundTask::Report(id) => id.clone(),
            BackgroundTask::Evidence(id) => domain::JobId(id.clone()),
        };
        cancel_in_session(state, &active, &job_id)
    });
    audit::record_protocol(state, case, "mcp.tasks.cancel.background", result.is_ok());
    result.map(|_| ()).map_err(|error| {
        tracing::warn!(action = "mcp.tasks.cancel.background", code = %error.code, "Background task cancellation failed");
        TaskExit::Error(ErrorData::internal_error("Background task cancellation failed", None))
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/mcp_host/task_monitor.rs"]
mod tests;
