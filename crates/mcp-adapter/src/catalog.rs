use super::McpHostServiceError;
use std::sync::LazyLock;
mod core;
mod schema;
mod timeline;
use self::core::core_tools;
use timeline::timeline_tools;

use domain::mcp::{HostPolicy, HostTool, ToolAccess};
use schema::{
    identifier, job_snapshot_schema, metrics_schema, non_negative_integer, output_schema,
    page_limit, source_id,
};
use serde_json::{json, Value};
use transport::mcp_files::{
    analyze_image_steg_request_schema, analyze_image_steg_response_schema, close_request_schema,
    close_response_schema, extraction_request_schema, extraction_response_schema,
    list_response_schema, metadata_request_schema, metadata_response_schema, read_request_schema,
    read_response_schema,
};

#[derive(Clone, Copy)]
pub(super) enum QueryRoute {
    Case,
    File,
    Analysis,
}

static TOOLS: LazyLock<Vec<(HostTool, QueryRoute)>> = LazyLock::new(|| {
    [
        (core_tools(), QueryRoute::Case),
        (file_tools(), QueryRoute::File),
        (analysis_tools(), QueryRoute::Analysis),
        (timeline_tools(), QueryRoute::Case),
        (index_tools(), QueryRoute::Case),
    ]
    .into_iter()
    .flat_map(|(tools, route)| tools.into_iter().map(move |tool| (tool, route)))
    .collect()
});

pub fn tool_catalog() -> Vec<HostTool> {
    TOOLS.iter().map(|(tool, _)| tool.clone()).collect()
}

pub fn is_known_tool(name: &str) -> bool {
    find_tool(name).is_some()
}

pub(super) fn find_tool(name: &str) -> Option<&'static HostTool> {
    entry(name).map(|(tool, _)| tool)
}

pub(super) fn entry(name: &str) -> Option<&'static (HostTool, QueryRoute)> {
    TOOLS.iter().find(|(tool, _)| tool.name == name)
}

fn file_tools() -> Vec<HostTool> {
    [
        (
            "forensics.list_files",
            "分页列出数据源根目录或指定目录的文件，包含隐藏、系统及已删除条目。parentId 使用返回的目录 id。",
            json!({}),
            vec![],
        ),
        (
            "forensics.get_file_metadata",
            "读取文件或目录的元数据、时间戳和已记录哈希。fileRef 使用 list_files 或索引搜索返回的 evidenceRef。",
            json!({}),
            vec![],
        ),
        (
            "forensics.analyze_image_steg",
            "对当前案件中的 PNG/BMP 文件执行只读统计隐写分诊，返回三法融合评分、平面统计、局部热点及证据绑定；fileRef 使用 list_files 或索引搜索返回的 evidenceRef，不写入证据。",
            json!({}),
            vec![],
        ),
        (
            "forensics.open_registry_hive",
            "打开 source-scoped Registry hive 只读会话。",
            json!({}),
            vec![],
        ),
        (
            "forensics.resolve_registry_key",
            "在 Registry 会话中解析键路径。",
            json!({"sessionId":identifier(), "keyPath":{"type":"string","maxLength":4096}}),
            vec!["sessionId", "keyPath"],
        ),
        (
            "forensics.list_registry_subkeys",
            "分页列出 Registry 键的子键。",
            json!({"sessionId":identifier(), "keyId":identifier(), "limit":{"type":"integer","minimum":1,"maximum":200,"default":100}, "cursor":identifier()}),
            vec!["sessionId", "keyId"],
        ),
        (
            "forensics.list_registry_values",
            "分页列出 Registry 键的值元数据。",
            json!({"sessionId":identifier(), "keyId":identifier(), "limit":{"type":"integer","minimum":1,"maximum":200,"default":100}, "cursor":identifier()}),
            vec!["sessionId", "keyId"],
        ),
        (
            "forensics.read_registry_value_range",
            "读取 Registry 值的受限字节范围。",
            json!({"sessionId":identifier(), "keyId":identifier(), "valueId":identifier(), "offset":non_negative_integer(), "length":{"type":"integer","minimum":1,"maximum":65536,"default":65536}}),
            vec!["sessionId", "keyId", "valueId"],
        ),
        (
            "forensics.close_registry_hive",
            "关闭 Registry 只读会话并释放内存。",
            json!({"sessionId":identifier()}),
            vec!["sessionId"],
        ),
        (
            "forensics.read_file",
            "只读读取文件范围，单次长度为 1 至 65536 字节，缺省读取 65536 字节。首次按文件标识打开并返回句柄，后续传入该句柄续读；64 位位置使用十进制字符串，文本或 Base64 字节由响应内容字段区分。",
            json!({}),
            vec![],
        ),
        (
            "forensics.close_file",
            "关闭文件读取会话并释放资源。",
            json!({}),
            vec![],
        ),
        (
            "forensics.extract_file",
            "将当前案件中的普通文件提取到数据源对应的受控 exports 目录；未指定 relativePath 时使用原文件名。桌面调试可使用已验证的绝对路径。默认拒绝覆盖。",
            json!({}),
            vec![],
        ),
    ]
    .into_iter()
    .map(|(name, description, properties, required)| {
        if name == "forensics.extract_file" {
            tool_with_access(name, description, properties, required, false, true)
        } else {
            tool(name, description, properties, required)
        }
    })
    .collect()
}

fn analysis_tools() -> Vec<HostTool> {
    source_analysis_tools()
        .into_iter()
        .chain(extraction_analysis_tools())
        .chain(case_analysis_tools())
        .collect()
}

fn source_analysis_tools() -> Vec<HostTool> {
    [
        (
            "forensics.get_analysis_system_info",
            "读取数据源分析中的系统信息、启动历史和网络适配器。",
            source_id(),
            vec!["dataSourceId"],
        ),
        (
            "forensics.get_evidence_classification_summary",
            "读取证据构成、类型和分类统计。",
            source_id(),
            vec!["dataSourceId"],
        ),
        (
            "forensics.get_file_classification_board",
            "读取文件类型分类板；sampleSize 控制读取文件头的最大样本数。",
            json!({"dataSourceId":identifier(), "sampleSize":{"type":"integer","minimum":1,"maximum":5000,"default":300}}),
            vec!["dataSourceId"],
        ),
        (
            "forensics.get_registry_structured_summary",
            "读取结构化注册表摘要。",
            source_id(),
            vec!["dataSourceId"],
        ),
    ]
    .into_iter()
    .map(|(name, description, properties, required)| {
        tool(name, description, properties, required)
    })
    .collect()
}

fn extraction_analysis_tools() -> Vec<HostTool> {
    let source_page = json!({
        "dataSourceId":identifier(),
        "offset":non_negative_integer(),
        "limit":page_limit(500, 100)
    });
    [
        (
            "forensics.get_registry_summary",
            "分页读取注册表提取摘要。",
            source_page.clone(),
            vec!["dataSourceId"],
        ),
        (
            "forensics.get_browser_history_summary",
            "分页读取浏览器历史、下载、书签和扩展摘要。",
            source_page.clone(),
            vec!["dataSourceId"],
        ),
        (
            "forensics.get_email_summary",
            "分页读取邮件提取摘要。",
            source_page.clone(),
            vec!["dataSourceId"],
        ),
        (
            "forensics.get_event_log_events",
            "分页读取 Windows 事件日志；view 选择 boot、logon、process、account 或 application。",
            json!({"dataSourceId":identifier(), "view":{"type":"string","enum":["boot","logon","process","account","application"]}, "offset":non_negative_integer(), "limit":page_limit(500, 100)}),
            vec!["dataSourceId"],
        ),
        (
            "forensics.get_linux_artifact_summary",
            "分页读取 Linux 产物摘要。",
            source_page.clone(),
            vec!["dataSourceId"],
        ),
        (
            "forensics.list_linux_services",
            "分页读取 Linux systemd 服务配置、启用状态和 source-scoped 服务文件 ID。",
            source_page.clone(),
            vec!["dataSourceId"],
        ),
        (
            "forensics.list_docker_containers",
            "分页读取 Docker 容器元数据和 source-scoped 配置文件 ID。",
            source_page.clone(),
            vec!["dataSourceId"],
        ),
        (
            "forensics.list_docker_images",
            "分页读取 Docker 镜像元数据和来源文件 ID。",
            source_page.clone(),
            vec!["dataSourceId"],
        ),
        (
            "forensics.get_android_device_info",
            "读取 Android 设备信息。",
            source_id(),
            vec!["dataSourceId"],
        ),
        (
            "forensics.get_android_package_summary",
            "分页读取 Android 包摘要。",
            source_page,
            vec!["dataSourceId"],
        ),
        (
            "forensics.get_plugin_family_entries",
            "分页读取指定插件家族的条目，pluginId 和 family 由插件模块摘要返回。",
            json!({"dataSourceId":identifier(), "pluginId":identifier(), "family":identifier(), "offset":non_negative_integer(), "limit":page_limit(500, 100)}),
            vec!["dataSourceId", "pluginId", "family"],
        ),
        (
            "forensics.get_analysis_report",
            "读取指定数据源的操作系统、物理设备、浏览器及邮件结构化摘要。",
            source_id(),
            vec!["dataSourceId"],
        ),
    ]
    .into_iter()
    .map(|(name, description, properties, required)| {
        tool(name, description, properties, required)
    })
    .collect()
}

fn case_analysis_tools() -> Vec<HostTool> {
    [
        (
            "forensics.get_case_overview",
            "读取当前案件概览、时间线计数、关联统计和平台覆盖。",
            json!({}),
            vec![],
        ),
        (
            "forensics.get_correlation_snapshot",
            "分页读取当前案件的关联分析快照；节点、边、簇和线索使用同一 offset/limit。",
            json!({}),
            vec![],
        ),
        (
            "forensics.query_graph",
            "按类型化起始节点和边条件查询当前案件图关系。",
            json!({}),
            vec![],
        ),
        (
            "forensics.get_provenance_chain",
            "读取指定图边的来源规则、解析器和提取版本链。",
            json!({}),
            vec![],
        ),
    ]
    .into_iter()
    .map(|(name, description, properties, required)| tool(name, description, properties, required))
    .collect()
}

fn index_tools() -> Vec<HostTool> {
    let mut search = tool(
        "forensics.search_files",
        "搜索当前案件全局文件索引；返回完整证据引用，使用 nextCursor 继续读取结果。",
        json!({}),
        vec![],
    );
    search.input_schema = transport::search::request_schema();
    search.output_schema = transport::search::page_schema();
    vec![
        search,
        tool(
            "forensics.get_content_index_coverage",
            "读取指定数据源内容索引的构建覆盖度、过期状态和来源修订。",
            source_id(),
            vec!["dataSourceId"],
        ),
    ]
}

fn tool(name: &str, description: &str, properties: Value, required: Vec<&str>) -> HostTool {
    tool_with_access(name, description, properties, required, true, false)
}

fn tool_with_access(
    name: &str,
    description: &str,
    properties: Value,
    required: Vec<&str>,
    read_only: bool,
    destructive: bool,
) -> HostTool {
    HostTool {
        name: name.into(),
        description: description.into(),
        input_schema: match name {
            "forensics.get_correlation_snapshot" => transport::correlation::request_schema(),
            "forensics.query_graph" => transport::graph::mcp::query_schema(),
            "forensics.get_provenance_chain" => transport::graph::mcp::provenance_schema(),
            "forensics.get_job"
            | "forensics.cancel_job"
            | "forensics.get_task"
            | "forensics.start_content_index"
            | "forensics.start_report_export"
            | "forensics.list_files" => transport::mcp_management::request_schema(name)
                .expect("MCP operation Schema is registered"),
            "forensics.get_file_metadata" => metadata_request_schema(),
            "forensics.analyze_image_steg" => analyze_image_steg_request_schema(),
            "forensics.read_file" => read_request_schema(),
            "forensics.close_file" => close_request_schema(),
            "forensics.extract_file" => extraction_request_schema(),
            "forensics.get_analysis_report" => transport::report::analysis_request_schema(),
            "forensics.get_timeline_events" => transport::timeline::events_request_schema(),
            "forensics.get_timeline_event" => transport::timeline::event_request_schema(),
            "forensics.get_timeline_facets" => transport::timeline::facets_request_schema(),
            _ => transport::registry_browser::mcp::request_schema(name).unwrap_or_else(|| {
                json!({
                    "type":"object",
                    "properties":properties,
                    "required":required,
                    "additionalProperties":false
                })
            }),
        },
        output_schema: match name {
            "forensics.get_correlation_snapshot" => transport::correlation::page_schema(),
            "forensics.query_graph" => transport::graph::mcp::query_result_schema(),
            "forensics.get_provenance_chain" => transport::graph::mcp::provenance_result_schema(),
            "forensics.list_jobs" => json!({
                "type":"array",
                "items":job_snapshot_schema()
            }),
            "forensics.get_job" => job_snapshot_schema(),
            "forensics.get_mcp_metrics" => metrics_schema(),
            "forensics.read_file" => read_response_schema(),
            "forensics.close_file" => close_response_schema(),
            "forensics.list_files" => list_response_schema(),
            "forensics.get_file_metadata" => metadata_response_schema(),
            "forensics.analyze_image_steg" => analyze_image_steg_response_schema(),
            "forensics.extract_file" => extraction_response_schema(),
            "forensics.get_analysis_report" => transport::report::document_schema(),
            "forensics.get_timeline_events" => transport::timeline::page_schema(),
            "forensics.get_timeline_event" => transport::timeline::event_schema(),
            "forensics.get_timeline_facets" => transport::timeline::facets_schema(),
            _ => output_schema(),
        },
        access: if read_only && !destructive {
            ToolAccess::Read
        } else {
            ToolAccess::Write
        },
    }
}

pub fn validate_settings(settings: &HostPolicy) -> Result<(), McpHostServiceError> {
    if settings
        .disabled_tools
        .iter()
        .any(|name| !is_known_tool(name))
    {
        return Err(McpHostServiceError::InvalidInput);
    }
    Ok(())
}
