use super::{McpHostQueryContext, McpHostServiceError};
use serde_json::Value;

pub(super) fn execute_search_tool(
    context: &McpHostQueryContext<'_>,
    arguments: &Value,
) -> Result<Value, McpHostServiceError> {
    let request =
        transport::proto_json::from_value("meow.search.v1.SearchFilesRequest", arguments.clone())
            .map_err(|error| McpHostServiceError::Invalid(error.to_string()))?;
    let request =
        transport::search::request(request).map_err(|_| McpHostServiceError::InvalidInput)?;
    let result = app_services::search_service::search_files_request_for_case(
        &context.connection,
        context.case_root,
        &context.case_meta.id,
        &request,
        |_| {},
    )
    .map_err(McpHostServiceError::Search)?;
    let result = transport::search::page(result).map_err(|_| McpHostServiceError::InvalidInput)?;
    transport::proto_json::to_value("meow.search.v1.SearchFileResultPage", &result)
        .map_err(Into::into)
}
