use serde_json::Value;

use super::super::{McpHostAnalysisQueryContext, McpHostServiceError};

pub(super) fn case_overview(
    context: &McpHostAnalysisQueryContext<'_>,
) -> Result<Value, McpHostServiceError> {
    let overview = context
        .query
        .operations
        .case_overview(
            context.query.connection,
            context.query.case_root,
            &context.query.case_meta.id,
        )
        .map_err(|_| McpHostServiceError::Overview)?;
    let mut value = serde_json::to_value(overview)?;
    value["dataSources"] = super::super::data_sources::list_data_sources(&context.query)?;
    Ok(value)
}

pub(super) fn correlation_snapshot(
    context: &McpHostAnalysisQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let (offset, limit) = transport::correlation::request(arguments)
        .map_err(|error| McpHostServiceError::Invalid(error.message))?;
    let snapshot = context
        .query
        .operations
        .correlation_snapshot(
            context.query.connection,
            context.query.case_root,
            &context.query.case_meta.id,
        )
        .map_err(|_| McpHostServiceError::Correlation)?;
    let page = transport::correlation::page(snapshot, offset, limit)
        .map_err(|_| McpHostServiceError::Correlation)?;
    transport::proto_json::to_value("meow.correlation.v1.CorrelationSnapshotPage", &page)
        .map_err(McpHostServiceError::from)
}

pub(super) fn query_graph(
    context: &McpHostAnalysisQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let request = transport::graph::mcp::query_request(arguments)
        .map_err(|error| McpHostServiceError::Invalid(error.message))?;
    let result = context
        .query
        .operations
        .query_graph(
            context.query.connection,
            context.query.case_root,
            &context.query.case_meta.id,
            request,
        )
        .map_err(|_| McpHostServiceError::Correlation)?;
    transport::graph::mcp::query_result(result).map_err(|_| McpHostServiceError::Correlation)
}

pub(super) fn provenance_chain(
    context: &McpHostAnalysisQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let edge_id =
        transport::graph::mcp::provenance_request(&context.query.case_meta.id.0, arguments)
            .map_err(|error| McpHostServiceError::Invalid(error.message))?;
    let result = context
        .query
        .operations
        .provenance_chain(
            context.query.connection,
            context.query.case_root,
            &context.query.case_meta.id,
            &edge_id,
        )
        .map_err(|_| McpHostServiceError::Correlation)?;
    transport::graph::mcp::provenance_result(result).map_err(|_| McpHostServiceError::Correlation)
}
