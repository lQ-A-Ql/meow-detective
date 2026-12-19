use super::invocation::Invocation;
use crate::state::snapshot_active_case;
use crate::state::ActiveCaseSnapshot;
use crate::state::AppState;
use app_services::cases::{record_audit, AuditAction};
use serde_json::Value;
use transport::CommandError;

pub(super) fn record_protocol(
    state: &AppState,
    case: &super::context::CaseContext,
    operation: &str,
    success: bool,
) {
    let Ok(Some(active)) = snapshot_active_case(state) else {
        return;
    };
    if active.case_id != case.case_id || active.session_id != case.session_id {
        return;
    }
    let Ok(connection) = app_services::cases::open_existing_case_db(&active.db_path()) else {
        return;
    };
    let details = serde_json::json!({
        "serverId":"embedded",
        "operation":operation,
        "success":success,
        "entryPoint":"http"
    });
    let _ = record_audit(
        &connection,
        Some(&active.case_id),
        "http",
        &AuditAction::McpToolCall,
        Some(operation),
        &details,
    );
}

pub(super) fn record(
    state: &AppState,
    invocation: Option<&Invocation>,
    actor: &str,
    tool: &str,
    response: &Result<Value, CommandError>,
) -> Result<(), CommandError> {
    let active = match snapshot_active_case(state) {
        Ok(active) => active,
        Err(error) => {
            record_detached(invocation, actor, tool, response);
            return if error.code == "CONFLICT" {
                Ok(())
            } else {
                Err(error)
            };
        }
    };
    if let Some(active) = active.filter(|active| {
        invocation.is_some_and(|invocation| {
            invocation.case_id == active.case_id && invocation.session_id == active.session_id
        })
    }) {
        return record_for_active(
            &active,
            invocation.expect("matched invocation"),
            tool,
            response,
        );
    }
    record_detached(invocation, actor, tool, response);
    Ok(())
}

pub(super) fn record_detached(
    invocation: Option<&Invocation>,
    actor: &str,
    tool: &str,
    response: &Result<Value, CommandError>,
) {
    tracing::info!(
        actor,
        tool,
        success = response.is_ok(),
        request_id = invocation.map(|value| value.request_id.as_str()),
        case_id = invocation.map(|value| value.case_id.as_str()),
        error_code = response.as_ref().err().map(|error| error.code.as_str()),
        "MCP tool audit"
    );
}

pub(super) fn record_for_active(
    active: &ActiveCaseSnapshot,
    invocation: &Invocation,
    tool: &str,
    response: &Result<Value, CommandError>,
) -> Result<(), CommandError> {
    match persist_event(active, invocation, tool, response) {
        Ok(()) => {
            record_detached(Some(invocation), &invocation.actor, tool, response);
            Ok(())
        }
        Err(error) => {
            let response = Err(error.clone());
            record_detached(Some(invocation), &invocation.actor, tool, &response);
            Err(error)
        }
    }
}

pub(super) fn record_task_attempt(
    active: &ActiveCaseSnapshot,
    invocation: &Invocation,
    tool: &str,
) -> Result<(), CommandError> {
    let connection = app_services::cases::open_existing_case_db(&active.db_path())
        .map_err(CommandError::from_typed_service_error)?;
    let details = serde_json::json!({
        "serverId": "embedded",
        "toolName": tool,
        "phase": "before_dispatch",
        "requestId": invocation.request_id,
        "entryPoint": if invocation.http { "http" } else { "desktop" },
    });
    record_audit(
        &connection,
        Some(&active.case_id),
        &invocation.actor,
        &AuditAction::McpToolCall,
        Some(tool),
        &details,
    )
    .map_err(CommandError::from_typed_service_error)?;
    Ok(())
}

fn persist_event(
    active: &ActiveCaseSnapshot,
    invocation: &Invocation,
    tool: &str,
    response: &Result<Value, CommandError>,
) -> Result<(), CommandError> {
    let connection = app_services::cases::open_existing_case_db(&active.db_path())
        .map_err(CommandError::from_typed_service_error)?;
    let error = response.as_ref().err();
    let details = serde_json::json!({
        "serverId":"embedded", "toolName":tool, "success":response.is_ok(),
        "requestId":invocation.request_id,
        "entryPoint":if invocation.http { "http" } else { "desktop" },
        "errorCode":error.map(|error| &error.code), "category":error.map(|error| error.category.as_str()),
    });
    record_audit(
        &connection,
        Some(&active.case_id),
        &invocation.actor,
        &AuditAction::McpToolCall,
        Some(tool),
        &details,
    )
    .map_err(CommandError::from_typed_service_error)?;
    Ok(())
}
