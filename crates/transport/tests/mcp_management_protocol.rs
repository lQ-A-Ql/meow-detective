use prost::Message;
use serde_json::json;
use transport::{
    dto::mcp_host::{McpHostMetricsDto, McpHostToolCallResultDto},
    mcp_management,
    proto::meow::{common::v1 as common, mcp::v1 as wire},
    ApiErrorDto, CommandError,
};

#[test]
fn tool_arguments_preserve_nested_integer_ranges() {
    let expected = json!({
        "unsigned": u64::MAX,
        "signed": i64::MIN,
        "items": [null, false, 1.25, {"text": "evidence"}]
    });
    let request = wire::CallHostToolRequest {
        name: "forensics.read_file".into(),
        arguments: Some(transport::attributes::attribute(expected.clone()).unwrap()),
    };
    let decoded = wire::CallHostToolRequest::decode(request.encode_to_vec().as_slice()).unwrap();
    let request = mcp_management::call_request(decoded).unwrap();
    assert_eq!(request.arguments, expected);
}

#[test]
fn settings_and_tool_arguments_require_message_presence() {
    assert!(mcp_management::settings(wire::SetHostSettingsRequest::default()).is_err());
    assert!(mcp_management::call_request(wire::CallHostToolRequest::default()).is_err());
    let input = wire::CallHostToolRequest {
        name: "forensics.list_jobs".into(),
        arguments: Some(transport::attributes::attribute(json!([])).unwrap()),
    };
    assert!(mcp_management::call_request(input).is_err());
    let invalid = common::AttributeValue {
        value: Some(common::attribute_value::Value::Real(f64::NAN)),
    };
    assert!(transport::attributes::json(invalid).is_err());
}

#[test]
fn metrics_result_preserves_integer_precision_in_its_typed_branch() {
    let metrics = McpHostMetricsDto {
        running: true,
        active_requests: u32::MAX,
        queued_requests: 0,
        total_calls: u64::MAX,
        successful_calls: u64::MAX - 1,
        failed_calls: 1,
        cancelled_calls: 0,
        total_duration_ms: u64::MAX,
        average_duration_ms: 99,
        current_rss_mb: 512,
        peak_rss_mb: 1024,
    };
    let response = McpHostToolCallResultDto {
        success: true,
        data: Some(serde_json::to_value(metrics).unwrap()),
        error: None,
        error_details: None,
    };
    let encoded = mcp_management::call_response(Ok(("forensics.get_mcp_metrics".into(), response)));
    let decoded = wire::CallHostToolResponse::decode(encoded.as_slice()).unwrap();
    let Some(wire::call_host_tool_response::Result::Value(result)) = decoded.result else {
        panic!("successful MCP metrics response");
    };
    let Some(wire::host_tool_call_result::Outcome::Metrics(metrics)) = result.outcome else {
        panic!("typed MCP metrics outcome");
    };
    assert_eq!(metrics.total_calls, u64::MAX);
    assert_eq!(metrics.active_requests, u32::MAX);
}

#[test]
fn tool_failures_and_command_failures_have_separate_error_branches() {
    let mut error = ApiErrorDto::new("CANCELLED", "读取已取消", true);
    error.category = Some("cancelled".into());
    let response = McpHostToolCallResultDto {
        success: false,
        data: None,
        error: Some(error.message.clone()),
        error_details: Some(error),
    };
    let encoded = mcp_management::call_response(Ok(("forensics.read_file".into(), response)));
    let decoded = wire::CallHostToolResponse::decode(encoded.as_slice()).unwrap();
    let Some(wire::call_host_tool_response::Result::Value(result)) = decoded.result else {
        panic!("MCP tool call response");
    };
    let Some(wire::host_tool_call_result::Outcome::Error(error)) = result.outcome else {
        panic!("MCP tool error outcome");
    };
    assert_eq!(error.category, common::ErrorCategory::Cancelled as i32);
    assert!(error.retryable);

    let encoded =
        mcp_management::call_response(Err(CommandError::invalid_input("binary required")));
    assert!(matches!(
        wire::CallHostToolResponse::decode(encoded.as_slice())
            .unwrap()
            .result,
        Some(wire::call_host_tool_response::Result::Error(_))
    ));
}
