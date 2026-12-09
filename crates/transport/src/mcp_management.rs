use domain::mcp::{HostMetrics, HostPolicy, HostStatus, HostTool, ToolAccess, ToolCallRequest};
use prost::Message;
use serde_json::Value;

use crate::{proto::meow::mcp::v1 as wire, CommandError};
mod schema;
pub use schema::{job_schema, metrics_schema, request_schema};

pub const HOST_POLICY_VERSION: u32 = 1;

pub fn settings(input: wire::SetHostSettingsRequest) -> Result<HostPolicy, CommandError> {
    let settings = input
        .settings
        .ok_or_else(|| CommandError::invalid_input("MCP settings are required"))?;
    Ok(policy(settings))
}

pub fn policy(input: wire::HostSettings) -> HostPolicy {
    HostPolicy {
        enabled: input.enabled,
        disabled_tools: input.disabled_tools.into_iter().collect(),
    }
}

pub fn settings_message(policy: HostPolicy) -> wire::HostSettings {
    wire::HostSettings {
        enabled: policy.enabled,
        disabled_tools: policy.disabled_tools.into_iter().collect(),
        policy_version: Some(HOST_POLICY_VERSION),
    }
}

pub fn call_request(input: wire::CallHostToolRequest) -> Result<ToolCallRequest, CommandError> {
    let arguments = crate::attributes::json(
        input
            .arguments
            .ok_or_else(|| CommandError::invalid_input("MCP tool arguments are required"))?,
    )?;
    if !arguments.is_object() {
        return Err(CommandError::invalid_input(
            "MCP tool arguments must be an object",
        ));
    }
    Ok(ToolCallRequest {
        name: input.name,
        arguments,
    })
}

pub fn status_response(result: Result<HostStatus, CommandError>) -> Vec<u8> {
    use wire::host_status_response::Result;
    wire::HostStatusResponse {
        result: Some(match result {
            Ok(status) => Result::Value(wire::HostStatus {
                settings: Some(settings_message(status.policy)),
                running: status.listener.is_some(),
                endpoint: status
                    .listener
                    .map(|address| format!("http://{address}/mcp")),
                last_error: status.last_error,
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn tools_response(result: Result<Vec<HostTool>, CommandError>) -> Vec<u8> {
    use wire::list_host_tools_response::Result;
    let result = result.and_then(|tools| {
        tools
            .into_iter()
            .map(|tool| {
                Ok(wire::HostTool {
                    name: tool.name,
                    description: tool.description,
                    input_schema: Some(crate::attributes::attribute(tool.input_schema)?),
                    output_schema: Some(crate::attributes::attribute(tool.output_schema)?),
                    read_only: tool.access == ToolAccess::Read,
                    destructive: tool.access == ToolAccess::Write,
                })
            })
            .collect::<std::result::Result<_, CommandError>>()
    });
    wire::ListHostToolsResponse {
        result: Some(match result {
            Ok(items) => Result::Value(wire::HostTools { items }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn metrics(value: HostMetrics) -> wire::HostMetrics {
    let total_duration_ms = value.total_duration.as_millis() as u64;
    wire::HostMetrics {
        running: value.running,
        active_requests: value.active_requests,
        queued_requests: value.queued_requests,
        total_calls: value.total_calls,
        successful_calls: value.successful_calls,
        failed_calls: value.failed_calls,
        cancelled_calls: value.cancelled_calls,
        total_duration_ms,
        average_duration_ms: if value.total_calls == 0 {
            0
        } else {
            total_duration_ms / value.total_calls
        },
        current_rss_mb: value.current_rss_mb,
        peak_rss_mb: value.peak_rss_mb,
    }
}

pub fn call_response(
    result: Result<(String, Result<Value, CommandError>), CommandError>,
) -> Vec<u8> {
    use wire::call_host_tool_response::Result;
    wire::CallHostToolResponse {
        result: Some(
            match result.and_then(|(name, result)| tool_result(&name, result)) {
                Ok(value) => Result::Value(value),
                Err(error) => Result::Error(crate::rpc::error(error)),
            },
        ),
    }
    .encode_to_vec()
}

fn tool_result(
    name: &str,
    result: Result<Value, CommandError>,
) -> Result<wire::HostToolCallResult, CommandError> {
    use wire::host_tool_call_result::Outcome;
    let outcome = match result {
        Ok(value) if name == "forensics.get_mcp_metrics" => Outcome::Metrics(
            crate::proto_json::from_value("meow.mcp.v1.HostMetrics", value)
                .map_err(CommandError::from_typed_service_error)?,
        ),
        Ok(value) => Outcome::Value(crate::attributes::attribute(value)?),
        Err(error) => Outcome::Error(crate::rpc::error(error)),
    };
    Ok(wire::HostToolCallResult {
        outcome: Some(outcome),
    })
}
