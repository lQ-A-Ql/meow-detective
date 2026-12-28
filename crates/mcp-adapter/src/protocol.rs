//! Protocol metadata shared by every embedded server session.
use domain::mcp::ToolAccess;
use rmcp::model::{
    GetPromptRequestParams, GetPromptResponse, GetPromptResult, JsonObject, ListPromptsResult,
    ListResourceTemplatesResult, ListResourcesResult, ListToolsResult, Prompt, PromptArgument,
    PromptMessage, Resource, ResourceTemplate, Role, Tool, ToolAnnotations,
};
use rmcp::ErrorData;
use std::sync::Arc;

pub fn tools() -> ListToolsResult {
    let tools = crate::tool_catalog()
        .into_iter()
        .map(|tool| {
            let output = Arc::new(
                tool.output_schema
                    .as_object()
                    .cloned()
                    .expect("MCP output schema must be an object"),
            );
            Tool::new(
                tool.name,
                tool.description,
                tool.input_schema
                    .as_object()
                    .cloned()
                    .expect("MCP input schema must be an object"),
            )
            .with_raw_output_schema(output)
            .with_annotations(ToolAnnotations::from_raw(
                None,
                Some(tool.access == ToolAccess::Read),
                Some(tool.access == ToolAccess::Write),
                Some(tool.access == ToolAccess::Read),
                Some(false),
            ))
        })
        .collect();
    ListToolsResult {
        tools,
        ..Default::default()
    }
}

fn overview_uri(case_id: &str) -> String {
    format!("forensics://cases/{case_id}/overview")
}

pub fn resource_matches_case(uri: &str, case_id: &str) -> bool {
    uri == overview_uri(case_id) || uri == "forensics://cases/current/overview"
}

pub fn resources(case_id: &str) -> ListResourcesResult {
    ListResourcesResult::with_all_items(vec![Resource::new(overview_uri(case_id), "case-overview")
        .with_title("当前案件概览")
        .with_description("当前案件概览")])
}

pub fn resource_templates() -> ListResourceTemplatesResult {
    ListResourceTemplatesResult::with_all_items(vec![ResourceTemplate::new(
        "forensics://cases/{caseId}/overview",
        "case-overview-template",
    )
    .with_title("案件概览资源")])
}

struct Template {
    name: &'static str,
    title: &'static str,
    instructions: &'static str,
    source_required: bool,
    arguments: &'static [&'static str],
}

const TEMPLATES: &[Template] = &[
    Template {
        name: "case-overview",
        title: "案件概览调查模板",
        instructions: "先读取案件概览和数据源，再根据来源继续调查。",
        source_required: false,
        arguments: &["dataSourceId"],
    },
    Template {
        name: "linux-services-docker",
        title: "Linux 服务与 Docker 检查模板",
        instructions: "读取 Linux 服务、Docker 容器和镜像，再预览来源文件。",
        source_required: true,
        arguments: &["dataSourceId"],
    },
    Template {
        name: "timeline-investigation",
        title: "时间线调查模板",
        instructions: "从时间线、搜索和来源链逐步建立调查线索。",
        source_required: false,
        arguments: &["dataSourceId", "from", "to"],
    },
];

pub fn prompts() -> ListPromptsResult {
    ListPromptsResult::with_all_items(
        TEMPLATES
            .iter()
            .map(|template| {
                let arguments = template
                    .arguments
                    .iter()
                    .map(|&key| {
                        let argument = PromptArgument::new(key);
                        if key == "dataSourceId" && template.source_required {
                            argument.with_required(true)
                        } else {
                            argument
                        }
                    })
                    .collect();
                Prompt::new(template.name, Some(template.title), Some(arguments))
            })
            .collect(),
    )
}

pub fn prompt(
    case_id: &str,
    request: GetPromptRequestParams,
) -> Result<GetPromptResponse, ErrorData> {
    let template = TEMPLATES
        .iter()
        .find(|t| t.name == request.name)
        .ok_or_else(|| ErrorData::invalid_params("未知 Prompt", None))?;
    validate_arguments(template, &request.arguments.unwrap_or_default())?;
    Ok(GetPromptResponse::from(GetPromptResult::new(vec![
        PromptMessage::new_text(Role::User, template.instructions),
        PromptMessage::new_resource_link(
            Role::User,
            Resource::new(overview_uri(case_id), "case-overview"),
        ),
    ])))
}

fn validate_arguments(template: &Template, arguments: &JsonObject) -> Result<(), ErrorData> {
    if arguments
        .keys()
        .any(|key| !template.arguments.contains(&key.as_str()))
    {
        return Err(ErrorData::invalid_params("Prompt 参数无效", None));
    }
    let source_id = arguments.get("dataSourceId");
    if template.source_required && !source_id.is_some_and(serde_json::Value::is_string) {
        return Err(ErrorData::invalid_params("缺少数据源标识", None));
    }
    if source_id.is_some_and(|value| {
        value
            .as_str()
            .is_none_or(|id| id.is_empty() || id.len() > 256)
    }) {
        return Err(ErrorData::invalid_params("数据源标识无效", None));
    }
    for key in ["from", "to"] {
        if arguments.get(key).is_some_and(|value| {
            value.as_str().is_none_or(|text| {
                text.len() > 64 || chrono::DateTime::parse_from_rfc3339(text).is_err()
            })
        }) {
            return Err(ErrorData::invalid_params("时间范围参数无效", None));
        }
    }
    Ok(())
}
