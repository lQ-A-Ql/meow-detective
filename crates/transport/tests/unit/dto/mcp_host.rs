use super::*;
use serde_json::json;

#[test]
fn host_contract_round_trips_camel_case_and_omits_absent_errors() {
    let settings = McpHostSettingsDto {
        enabled: true,
        disabled_tools: vec!["forensics.get_current_case".into()],
        policy_version: 1,
    };
    let status = McpHostStatusDto {
        settings,
        running: true,
        endpoint: "http://127.0.0.1:3001/mcp".into(),
        last_error: None,
    };
    let value = serde_json::to_value(status).unwrap();
    assert_eq!(
        value["settings"]["disabledTools"][0],
        "forensics.get_current_case"
    );
    assert!(value.get("lastError").is_none());
    let decoded: McpHostStatusDto = serde_json::from_value(value).unwrap();
    assert!(decoded.running);
    let defaults = McpHostSettingsDto::default();
    assert!(defaults.enabled);
    assert!(defaults.disabled_tools.is_empty());
    let legacy =
        serde_json::from_value::<McpHostSettingsDto>(json!({"enabled":false,"disabledTools":[]}))
            .unwrap();
    assert_eq!(legacy.policy_version, 0);
    assert!(
        serde_json::from_value::<McpHostSettingsDto>(json!({"enabled":true,"host":"0.0.0.0"}))
            .is_err()
    );
}

#[test]
fn tools_and_calls_preserve_schema_and_arguments() {
    let tool = McpHostToolDto {
        name: "forensics.get_data_source".into(),
        description: "Read source".into(),
        input_schema: json!({"type":"object"}),
        output_schema: json!({"type":["object","array"]}),
        read_only: true,
        destructive: false,
    };
    let value = serde_json::to_value(tool).unwrap();
    assert!(value.get("inputSchema").is_some());
    assert!(value.get("outputSchema").is_some());
    assert_eq!(value["readOnly"], true);
    assert_eq!(value["destructive"], false);
    let _: McpHostToolDto = serde_json::from_value(value).unwrap();
    let request: McpHostToolCallRequestDto =
        serde_json::from_value(json!({"name":"forensics.list_data_sources"})).unwrap();
    assert_eq!(request.arguments, json!({}));
    let request_value = serde_json::to_value(request).unwrap();
    let _: McpHostToolCallRequestDto = serde_json::from_value(request_value).unwrap();
    let result = McpHostToolCallResultDto {
        success: true,
        data: Some(json!([])),
        error: None,
        error_details: None,
    };
    let value = serde_json::to_value(result).unwrap();
    assert!(value.get("error").is_none());
    assert!(value.get("errorDetails").is_none());
    assert!(
        serde_json::from_value::<McpHostToolCallResultDto>(value)
            .unwrap()
            .success
    );
}

#[test]
fn tool_errors_preserve_error_code_category_and_recovery_state() {
    let mut error = crate::ApiErrorDto::new("CANCELLED", "读取已取消", true);
    error.category = Some("cancelled".into());
    let response = McpHostToolCallResultDto {
        success: false,
        data: None,
        error: Some(error.message.clone()),
        error_details: Some(error),
    };
    let value = serde_json::to_value(response).unwrap();
    assert_eq!(value["errorDetails"]["category"], "cancelled");
    let decoded: McpHostToolCallResultDto = serde_json::from_value(value).unwrap();
    let error = decoded.error_details.unwrap();
    assert_eq!(error.code, "CANCELLED");
    assert!(error.recoverable);
}

#[test]
fn file_listing_and_extraction_requests_round_trip() {
    let list: McpHostListFilesRequestDto =
        serde_json::from_value(json!({"dataSourceId":"source"})).unwrap();
    assert_eq!(list.limit, 100);
    assert_eq!(list.offset, 0);
    let value = serde_json::to_value(list).unwrap();
    assert!(value.get("parentId").is_none());
    let _: McpHostListFilesRequestDto = serde_json::from_value(value).unwrap();
    let metadata: McpHostFileRequestDto =
        serde_json::from_value(json!({"fileId":"ds:source:file"})).unwrap();
    let _: McpHostFileRequestDto =
        serde_json::from_value(serde_json::to_value(metadata).unwrap()).unwrap();
    let extract: McpHostExtractFileRequestDto = serde_json::from_value(json!({
        "fileId":"ds:source:file",
        "destinationPath":"C:\\Exports\\file.bin"
    }))
    .unwrap();
    assert!(!extract.overwrite);
    extract.validate().unwrap();
    let _: McpHostExtractFileRequestDto =
        serde_json::from_value(serde_json::to_value(extract).unwrap()).unwrap();
}
