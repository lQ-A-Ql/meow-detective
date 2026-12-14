use domain::mcp::HostTool;
use serde_json::json;

use super::{schema::identifier, tool, tool_with_access};

pub(super) fn core_tools() -> Vec<HostTool> {
    case_tools()
        .into_iter()
        .chain(task_tools())
        .chain(report_tools())
        .chain(std::iter::once(tool(
            "forensics.get_mcp_metrics",
            "读取 MCP 服务运行、队列、调用计数和平均耗时指标。",
            json!({}),
            vec![],
        )))
        .collect()
}

fn case_tools() -> Vec<HostTool> {
    [
        (
            "forensics.get_current_case",
            "读取当前打开案件的基本信息。",
            json!({}),
            vec![],
        ),
        (
            "forensics.list_data_sources",
            "读取当前案件的数据源摘要、分区及处理状态。",
            json!({}),
            vec![],
        ),
        (
            "forensics.get_data_source",
            "读取指定数据源的摘要、分区及哈希状态。",
            json!({"dataSourceId":identifier()}),
            vec!["dataSourceId"],
        ),
        (
            "forensics.list_plugin_modules",
            "读取指定数据源的插件模块、版本和家族数量。",
            json!({"dataSourceId":identifier()}),
            vec!["dataSourceId"],
        ),
        (
            "forensics.get_plugin_module",
            "读取指定数据源上一个插件的版本和家族数量。",
            json!({"dataSourceId":identifier(), "pluginId":identifier()}),
            vec!["dataSourceId", "pluginId"],
        ),
    ]
    .into_iter()
    .map(|(name, description, properties, required)| tool(name, description, properties, required))
    .collect()
}

fn task_tools() -> Vec<HostTool> {
    [
        (
            "forensics.list_jobs",
            "读取当前案件最近任务的状态、进度和结果摘要。",
            json!({}),
            vec![],
        ),
        (
            "forensics.get_job",
            "读取当前案件指定任务的状态和进度。",
            json!({}),
            vec![],
        ),
        (
            "forensics.get_task",
            "读取当前案件证据任务的状态、进度和已发布结果。",
            json!({}),
            vec![],
        ),
        (
            "forensics.cancel_job",
            "请求取消当前案件中的后台任务，并返回取消请求是否已写入任务状态。",
            json!({}),
            vec![],
        ),
        (
            "forensics.start_content_index",
            "为指定数据源创建内容索引任务并返回任务标识。",
            json!({}),
            vec![],
        ),
    ]
    .into_iter()
    .map(|(name, description, properties, required)| {
        if matches!(
            name,
            "forensics.cancel_job" | "forensics.start_content_index"
        ) {
            tool_with_access(name, description, properties, required, false, true)
        } else {
            tool(name, description, properties, required)
        }
    })
    .collect()
}

fn report_tools() -> Vec<HostTool> {
    [
        (
            "forensics.list_report_templates",
            "读取当前版本支持的报告模板。",
            json!({}),
            vec![],
        ),
        (
            "forensics.get_report_history",
            "读取当前案件已生成报告的历史记录。",
            json!({}),
            vec![],
        ),
        (
            "forensics.start_report_export",
            "创建报告导出任务并返回任务标识。",
            json!({}),
            vec![],
        ),
    ]
    .into_iter()
    .map(|(name, description, properties, required)| {
        if name == "forensics.start_report_export" {
            tool_with_access(name, description, properties, required, false, true)
        } else {
            tool(name, description, properties, required)
        }
    })
    .collect()
}
