use super::super::{
    audit,
    context::CaseContext,
    execution::{call_with_binding, cancel_in_session, BackgroundTask},
    HostContext,
};
use domain::{evidence_task::EvidenceTaskState, job_query::JobStatus};
use rmcp::{
    model::CallToolResult,
    task_manager::{TaskContext, TaskExit},
    ErrorData,
};
use serde_json::{json, Value};
use std::{
    sync::{Arc, OnceLock},
    time::Duration,
};
use tokio_util::sync::CancellationToken;

pub(super) async fn run(
    state: HostContext,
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
    if let Some(task) = binding.get() {
        let result =
            wait_for_background_task(&state, &case, result.ok(), task, &task_context).await?;
        return Ok(CallToolResult::structured(result));
    }
    match result {
        Ok(_) => Err(ErrorData::internal_error("Missing task binding", None).into()),
        Err(error) if task_context.is_cancel_requested() => {
            if error.category == "cancelled" {
                Err(TaskExit::Cancelled)
            } else {
                Err(ErrorData::internal_error("Task submission failed", None).into())
            }
        }
        Err(error) => Ok(super::error_response(error)),
    }
}

fn identity(task: &BackgroundTask) -> Value {
    match task {
        BackgroundTask::Report(id) => json!({"jobId":id.0}),
        BackgroundTask::Evidence(id) => json!({"taskId":id}),
    }
}

fn observation_error(task: &BackgroundTask) -> TaskExit {
    let mut data = identity(task);
    data["code"] = json!("MCP_TASK_OBSERVATION_FAILED");
    TaskExit::Error(ErrorData::internal_error(
        "Cannot confirm task outcome. Check the original background ID before resubmitting.",
        Some(data),
    ))
}

fn business_failure(task: &BackgroundTask) -> TaskExit {
    let mut data = identity(task);
    data["code"] = json!("MCP_BACKGROUND_TASK_FAILED");
    data["status"] = json!("failed");
    TaskExit::Error(ErrorData::internal_error(
        "Background task failed",
        Some(data),
    ))
}

enum Observation {
    Pending,
    Active,
    Finished(&'static str, Value),
}

async fn wait_for_background_task(
    state: &HostContext,
    case: &CaseContext,
    submission: Option<Value>,
    task: &BackgroundTask,
    task_context: &TaskContext,
) -> Result<Value, TaskExit> {
    let mut cancel_sent = false;
    loop {
        let cancel = !cancel_sent && task_context.is_cancel_requested();
        let observer = state.clone();
        let bound_case = case.clone();
        let background = task.clone();
        let observation = tokio::task::spawn_blocking(move || {
            observe(&observer, &bound_case, &background, cancel)
        })
        .await
        .map_err(|_| observation_error(task))??;
        cancel_sent |= cancel;
        match observation {
            Observation::Finished(status, snapshot) => {
                let mut result = submission.unwrap_or_else(|| identity(task));
                let data = result
                    .as_object_mut()
                    .ok_or_else(|| observation_error(task))?;
                data.insert("status".into(), json!(status));
                data.insert("task".into(), snapshot);
                return Ok(result);
            }
            // A failed handoff may leave recoverable work pending without a worker.
            Observation::Pending if submission.is_none() => return Err(observation_error(task)),
            Observation::Pending | Observation::Active => {}
        }
        tokio::select! {
            _ = task_context.cancelled(), if !cancel_sent => {}
            _ = tokio::time::sleep(Duration::from_millis(250)) => {}
        }
    }
}

fn observe(
    state: &HostContext,
    case: &CaseContext,
    task: &BackgroundTask,
    cancel: bool,
) -> Result<Observation, TaskExit> {
    let current = read_background_task(state, case, task)?;
    if !cancel || matches!(current, Observation::Finished(..)) {
        return Ok(current);
    }
    let cancellation = cancel_background_task(state, case, task);
    // Publication can win the race even if the cancellation request failed.
    let final_state = read_background_task(state, case, task)?;
    if !matches!(final_state, Observation::Finished(..)) {
        cancellation?;
    }
    Ok(final_state)
}

fn read_background_task(
    state: &HostContext,
    case: &CaseContext,
    task: &BackgroundTask,
) -> Result<Observation, TaskExit> {
    let active = state
        .cases
        .snapshot()
        .map_err(|_| observation_error(task))?
        .ok_or_else(|| observation_error(task))?;
    if active.case_id != case.case_id || active.session_id != case.session_id {
        return Err(observation_error(task));
    }
    state
        .cases
        .with_case_read_session(&active, |connection| {
            Ok(read_observation(connection, &active, task))
        })
        .map_err(|_| observation_error(task))?
}

fn read_observation(
    connection: &app_services::cases::CaseReadSession,
    active: &crate::state::ActiveCaseSnapshot,
    task: &BackgroundTask,
) -> Result<Observation, TaskExit> {
    match task {
        BackgroundTask::Report(job_id) => {
            let snapshot = app_services::tasks::get_job_from_db(connection, job_id)
                .map_err(|_| observation_error(task))?;
            match snapshot.status {
                JobStatus::Pending => Ok(Observation::Pending),
                JobStatus::Running | JobStatus::Cancelling => Ok(Observation::Active),
                JobStatus::Cancelled => Err(TaskExit::Cancelled),
                JobStatus::Failed => Err(business_failure(task)),
                JobStatus::Completed | JobStatus::Warning => Ok(Observation::Finished(
                    snapshot.status.as_str(),
                    transport::jobs::snapshot_json(snapshot)
                        .map_err(|_| observation_error(task))?,
                )),
            }
        }
        BackgroundTask::Evidence(task_id) => {
            let snapshot = app_services::tasks::get(connection, &active.meta.id, task_id)
                .map_err(|_| observation_error(task))?;
            match snapshot.state {
                EvidenceTaskState::Queued => Ok(Observation::Pending),
                EvidenceTaskState::Running | EvidenceTaskState::Cancelling => {
                    Ok(Observation::Active)
                }
                EvidenceTaskState::Cancelled => Err(TaskExit::Cancelled),
                EvidenceTaskState::Failed => Err(business_failure(task)),
                EvidenceTaskState::Completed => {
                    let status = snapshot.state.as_str();
                    let message = transport::evidence_tasks::task_to_proto(snapshot)
                        .map_err(|_| observation_error(task))?;
                    let value =
                        transport::proto_json::to_value("meow.tasks.v1.EvidenceTask", &message)
                            .map_err(|_| observation_error(task))?;
                    Ok(Observation::Finished(status, value))
                }
            }
        }
    }
}

fn cancel_background_task(
    state: &HostContext,
    case: &CaseContext,
    task: &BackgroundTask,
) -> Result<(), TaskExit> {
    let result = state.cases.snapshot().and_then(|active| {
        let active = active.ok_or_else(transport::CommandError::no_active_case)?;
        if active.case_id != case.case_id || active.session_id != case.session_id {
            return Err(transport::CommandError::conflict("Case context changed"));
        }
        let job_id = match task {
            BackgroundTask::Report(id) => id.clone(),
            BackgroundTask::Evidence(id) => domain::JobId(id.clone()),
        };
        let cancellation = cancel_in_session(state, &active, &job_id);
        audit::record_protocol_in_session(
            &active,
            "mcp.tasks.cancel.background",
            cancellation.is_ok(),
        );
        cancellation
    });
    result.map(|_| ()).map_err(|error| {
        tracing::warn!(action = "mcp.tasks.cancel.background", code = %error.code, "Background task cancellation failed");
        observation_error(task)
    })
}

#[cfg(test)]
#[path = "../../../tests/unit/mcp_host/task_monitor.rs"]
mod tests;
