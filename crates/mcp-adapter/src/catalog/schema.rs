use serde_json::{json, Value};
const MCP_MAX_SAFE_OFFSET: u64 = 9_007_199_254_740_991;

pub(super) fn output_schema() -> Value {
    json!({
        "type":["object","array","string","number","boolean","null"],
        "description":"结构化工具结果；具体字段随工具版本保持稳定。"
    })
}

pub(super) fn job_snapshot_schema() -> Value {
    transport::mcp_management::job_schema()
}

pub(super) fn metrics_schema() -> Value {
    transport::mcp_management::metrics_schema()
}

pub(super) fn identifier() -> Value {
    json!({"type":"string", "minLength":1, "maxLength":256})
}

pub(super) fn non_negative_integer() -> Value {
    json!({"type":"integer", "minimum":0, "maximum":MCP_MAX_SAFE_OFFSET, "default":0})
}

pub(super) fn page_limit(maximum: u32, default: u32) -> Value {
    json!({"type":"integer", "minimum":1, "maximum":maximum, "default":default})
}

pub(super) fn source_id() -> Value {
    json!({"dataSourceId":identifier()})
}
