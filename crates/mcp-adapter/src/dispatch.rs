use crate::{
    catalog::{entry, QueryRoute},
    execute_analysis_tool, execute_tool, files_codec, report_codec, McpHostAnalysisQueryContext,
    McpHostFileQueryContext, McpHostServiceError,
};
use analysis_core::analysis_service::AnalysisSourceReadRuntime;
use domain::mcp::ToolCallRequest;
use serde_json::Value;
use std::time::Duration;

pub fn request_timeout(name: &str) -> Duration {
    Duration::from_secs(match name {
        "forensics.read_file" | "forensics.analyze_image_steg" => 60,
        _ => 30,
    })
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum HostOperation {
    CancelJob,
    Metrics,
    StartContentIndex,
    StartReportExport,
    ExtractFile,
}

pub fn host_operation(name: &str) -> Option<HostOperation> {
    match name {
        "forensics.cancel_job" => Some(HostOperation::CancelJob),
        "forensics.get_mcp_metrics" => Some(HostOperation::Metrics),
        "forensics.start_content_index" => Some(HostOperation::StartContentIndex),
        "forensics.start_report_export" => Some(HostOperation::StartReportExport),
        "forensics.extract_file" => Some(HostOperation::ExtractFile),
        _ => None,
    }
}

pub fn is_background_task(name: &str) -> bool {
    matches!(
        host_operation(name),
        Some(HostOperation::StartContentIndex | HostOperation::StartReportExport)
    )
}

pub fn execute_query(
    context: McpHostFileQueryContext<'_>,
    request: &ToolCallRequest,
    track: impl FnOnce(String) -> Result<(), McpHostServiceError>,
) -> Result<Value, McpHostServiceError> {
    let name = request.name.as_str();
    let arguments = &request.arguments;
    let (_, route) = entry(name).ok_or(McpHostServiceError::InvalidInput)?;
    match route {
        QueryRoute::Case => execute_tool(context.query, name, arguments),
        QueryRoute::File => files_codec::execute(context, name, arguments, track),
        QueryRoute::Analysis if name == "forensics.get_analysis_report" => {
            report_codec::execute(&context.query, arguments)
        }
        QueryRoute::Analysis => {
            let runtime = AnalysisSourceReadRuntime::with_bitlocker_runtime(
                context.bitlocker_runtime.clone(),
            );
            execute_analysis_tool(
                McpHostAnalysisQueryContext {
                    query: context.query,
                    runtime: &runtime,
                },
                name,
                arguments,
            )
        }
    }
}
