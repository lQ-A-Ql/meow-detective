use app_services::mcp_host_service::{
    read_analysis_report, McpHostQueryContext, McpHostServiceError,
};
use serde_json::Value;
use transport::proto::meow::report::v1 as wire;

pub(super) fn execute(
    query: &McpHostQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let request: wire::GetAnalysisReportRequest = transport::proto_json::from_value(
        "meow.report.v1.GetAnalysisReportRequest",
        arguments.clone(),
    )
    .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?;
    if request.data_source_id.trim().is_empty() {
        return Err(McpHostServiceError::InvalidInput);
    }
    let receipts = request
        .analysis_receipts
        .into_iter()
        .map(transport::receipt_reference::from_proto)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?;
    let document = read_analysis_report(query, &request.data_source_id, receipts)?;
    Ok(transport::proto_json::to_value(
        "meow.report.v1.ReportDocument",
        &transport::report::document(document),
    )?)
}
