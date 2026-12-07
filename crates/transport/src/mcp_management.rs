use prost::Message;

use crate::{
    dto::mcp_host::{
        McpHostMetricsDto, McpHostSettingsDto, McpHostStatusDto, McpHostToolCallRequestDto,
        McpHostToolCallResultDto, McpHostToolDto,
    },
    proto::meow::mcp::v1 as wire,
    CommandError,
};

pub fn settings(input: wire::SetHostSettingsRequest) -> Result<McpHostSettingsDto, CommandError> {
    let settings = input
        .settings
        .ok_or_else(|| CommandError::invalid_input("MCP settings are required"))?;
    Ok(McpHostSettingsDto {
        enabled: settings.enabled,
        disabled_tools: settings.disabled_tools,
        policy_version: crate::dto::mcp_host::MCP_HOST_POLICY_VERSION,
    })
}

pub fn call_request(
    input: wire::CallHostToolRequest,
) -> Result<McpHostToolCallRequestDto, CommandError> {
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
    Ok(McpHostToolCallRequestDto {
        name: input.name,
        arguments,
    })
}

pub fn status_response(result: Result<McpHostStatusDto, CommandError>) -> Vec<u8> {
    use wire::host_status_response::Result;
    wire::HostStatusResponse {
        result: Some(match result {
            Ok(status) => Result::Value(wire::HostStatus {
                settings: Some(wire::HostSettings {
                    enabled: status.settings.enabled,
                    disabled_tools: status.settings.disabled_tools,
                    policy_version: Some(status.settings.policy_version),
                }),
                running: status.running,
                endpoint: status.endpoint,
                last_error: status.last_error,
            }),
            Err(error) => Result::Error(crate::rpc::error(error)),
        }),
    }
    .encode_to_vec()
}

pub fn tools_response(result: Result<Vec<McpHostToolDto>, CommandError>) -> Vec<u8> {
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
                    read_only: tool.read_only,
                    destructive: tool.destructive,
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

pub fn call_response(result: Result<(String, McpHostToolCallResultDto), CommandError>) -> Vec<u8> {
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
    result: McpHostToolCallResultDto,
) -> Result<wire::HostToolCallResult, CommandError> {
    use wire::host_tool_call_result::Outcome;
    let outcome = if result.success {
        let data = result
            .data
            .ok_or_else(|| CommandError::internal("MCP tool success must contain data"))?;
        if name == "forensics.get_mcp_metrics" {
            let metrics: McpHostMetricsDto =
                serde_json::from_value(data).map_err(CommandError::from_typed_service_error)?;
            Outcome::Metrics(wire::HostMetrics {
                running: metrics.running,
                active_requests: metrics.active_requests,
                queued_requests: metrics.queued_requests,
                total_calls: metrics.total_calls,
                successful_calls: metrics.successful_calls,
                failed_calls: metrics.failed_calls,
                cancelled_calls: metrics.cancelled_calls,
                total_duration_ms: metrics.total_duration_ms,
                average_duration_ms: metrics.average_duration_ms,
                current_rss_mb: metrics.current_rss_mb,
                peak_rss_mb: metrics.peak_rss_mb,
            })
        } else {
            Outcome::Value(crate::attributes::attribute(data)?)
        }
    } else {
        let error = result
            .error_details
            .ok_or_else(|| CommandError::internal("MCP tool failure must contain error details"))?;
        Outcome::Error(crate::rpc::error(CommandError {
            code: error.code,
            message: error.message,
            category: error.category.ok_or_else(|| {
                CommandError::internal("MCP tool failure must contain an error category")
            })?,
            details: error.details.map(Box::new),
            recoverable: Some(error.recoverable),
            suggestion: error.suggestion,
        }))
    };
    Ok(wire::HostToolCallResult {
        outcome: Some(outcome),
    })
}
