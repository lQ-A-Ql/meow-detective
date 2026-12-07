use serde_json::json;
use transport::dto::mcp_host::McpHostToolDto;

pub(super) fn timeline_tools() -> Vec<McpHostToolDto> {
    [
        (
            "forensics.get_timeline_events",
            "分页读取当前案件时间线；offset 最大为 10000，继续分页使用返回的 nextCursor 作为 cursor，并将 offset 设为 0；支持 RFC3339 时间范围和 eventType 过滤。",
        ),
        (
            "forensics.get_timeline_event",
            "使用时间线查询返回的 evidenceRef 读取同一版本事件。",
        ),
        (
            "forensics.get_timeline_facets",
            "读取时间线总数、事件类型、数据源和直方图分布。",
        ),
    ]
    .into_iter()
    .map(|(name, description)| super::tool(name, description, json!({}), vec![]))
    .collect()
}
