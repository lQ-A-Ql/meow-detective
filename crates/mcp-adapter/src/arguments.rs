use super::{catalog::find_tool, McpHostServiceError};
use serde_json::Value;

pub(super) fn validate_arguments(name: &str, arguments: &Value) -> Result<(), McpHostServiceError> {
    match name {
        "forensics.get_correlation_snapshot"
        | "forensics.query_graph"
        | "forensics.get_provenance_chain"
        | "forensics.get_timeline_events"
        | "forensics.get_timeline_event"
        | "forensics.get_timeline_facets"
        | "forensics.search_files"
        | "forensics.get_file_classification_board" => {
            if !arguments.is_object() {
                return Err(McpHostServiceError::InvalidInput);
            }
            return Ok(());
        }
        "forensics.get_job" => {
            required_string(arguments, "jobId")?;
            return Ok(());
        }
        "forensics.get_task" => {
            required_string(arguments, "taskId")?;
            return Ok(());
        }
        _ => {}
    }
    let tool = find_tool(name)
        .ok_or_else(|| McpHostServiceError::NotFoundDetail(format!("工具 {name}")))?;
    let fields = arguments
        .as_object()
        .ok_or_else(|| McpHostServiceError::Invalid("arguments 必须是 JSON 对象".to_string()))?;
    let properties = &tool.input_schema["properties"];
    for key in tool.input_schema["required"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if key.as_str().and_then(|key| fields.get(key)).is_none() {
            return Err(McpHostServiceError::Invalid(format!(
                "缺少必填字段 {}",
                key.as_str().unwrap_or("unknown")
            )));
        }
    }
    for (key, value) in fields {
        let schema = properties
            .get(key)
            .ok_or_else(|| McpHostServiceError::Invalid(format!("不支持字段 {key}")))?;
        if !valid_field(value, schema) {
            return Err(McpHostServiceError::Invalid(format!(
                "字段 {key} 的值不符合 schema"
            )));
        }
    }
    Ok(())
}

pub(super) fn active_case_arguments(
    case_id: &str,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let mut fields = arguments
        .as_object()
        .cloned()
        .ok_or_else(|| McpHostServiceError::Invalid("arguments must be an object".into()))?;
    if fields.contains_key("caseId") || fields.contains_key("case_id") {
        return Err(McpHostServiceError::Invalid(
            "case identity belongs to the active MCP session".into(),
        ));
    }
    fields.insert("caseId".into(), case_id.into());
    Ok(Value::Object(fields))
}

pub(super) fn required_string<'a>(
    arguments: &'a Value,
    key: &str,
) -> Result<&'a str, McpHostServiceError> {
    arguments
        .get(key)
        .and_then(Value::as_str)
        .filter(|value| !value.trim().is_empty() && value.len() <= 256)
        .ok_or_else(|| McpHostServiceError::Invalid(format!("字段 {key} 必须是非空字符串")))
}

fn valid_field(value: &Value, schema: &Value) -> bool {
    let valid = match schema["type"].as_str() {
        Some("string") => value.as_str().is_some_and(|text| {
            text.chars().count() as u64 >= schema["minLength"].as_u64().unwrap_or(0)
                && text.len() as u64 <= schema["maxLength"].as_u64().unwrap_or(u64::MAX)
        }),
        Some("integer") => value.as_u64().is_some_and(|number| {
            number >= schema["minimum"].as_u64().unwrap_or(0)
                && number <= schema["maximum"].as_u64().unwrap_or(u64::MAX)
        }),
        Some("number") => value.as_f64().is_some_and(|number| {
            number >= schema["minimum"].as_f64().unwrap_or(f64::MIN)
                && number <= schema["maximum"].as_f64().unwrap_or(f64::MAX)
        }),
        Some("boolean") => value.is_boolean(),
        Some("array") => value.as_array().is_some_and(|items| {
            items.len() as u64 <= schema["maxItems"].as_u64().unwrap_or(u64::MAX)
                && items.iter().all(|item| valid_field(item, &schema["items"]))
        }),
        _ => false,
    };
    valid
        && schema["enum"]
            .as_array()
            .is_none_or(|choices| choices.contains(value))
}
